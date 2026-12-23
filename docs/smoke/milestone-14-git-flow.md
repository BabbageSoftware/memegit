# Milestone 14 smoke check: git flow

This checks what only the real window shows of git flow: the `Git flow` button and its menu,
set up and its settings, starting a feature, a release and a hotfix, finishing each as a chain
of steps (one that stops on a conflict and is carried on), undo after a finish, and `Push tag
NAME`. It takes about fifty minutes. Tick each box when you see what it describes. If
something looks different, write down what you saw next to the step.

Each step is one thing to do and one thing to see.

You need:

- memegit built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/memegit.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- VoiceOver (Cmd+F5) for the steps that name it.
- Repositories made for this session, in a folder of their own. Copy these lines into
  Terminal as they are. They stop without touching anything if `~/gf-smoke` exists already
  (remove it first, or move it away). They set each repository's own `user.name` and
  `user.email`, so your global Git settings are not used or changed. The only push goes to
  the bare `remote.git` made here; nothing else is pushed anywhere.

  ```sh
  if [ -e ~/gf-smoke ]; then echo "~/gf-smoke exists: remove it first"; else
  mkdir ~/gf-smoke && cd ~/gf-smoke &&
  git init -q --bare -b main remote.git &&
  git clone -q remote.git work 2>/dev/null && cd work &&
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid" &&
  printf 'version 1.3\n' > notes.txt && git add notes.txt && git commit -qm "First" &&
  git push -q origin main &&
  git branch topic &&
  cd .. && git init -q -b trunk detached && cd detached &&
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid" &&
  git commit -q --allow-empty -m one && git branch topic && git switch -q --detach &&
  cd .. && git init -q -b main empty &&
  echo "ready: ~/gf-smoke/work, ~/gf-smoke/detached and ~/gf-smoke/empty"; fi
  ```

  `work` is a clone of `remote.git` holding `main` (pushed, so `origin/main` is there) and a
  plain branch `topic`; git flow is not set up. `detached` has the branches `trunk` and
  `topic`, neither `main` nor `master`, and HEAD detached. `empty` has no commit yet.

- When you are done: `rm -rf ~/gf-smoke`.

## 1. Set up

1. [ ] Open `~/gf-smoke/work`. The toolbar has a `Git flow` button between `Branch` and
   `Stash`, its icon readable at its size and in the weight of its neighbours, in the light and
   the dark theme. Its caption `Git flow` fits under the icon without crowding.
2. [ ] Press `Git flow`: a menu opens directly under the button, its left edge on the button's,
   holding only `Set up git flow…`, with the focus on it. Escape closes it and the focus is back
   on the button. Make the window narrow so the button is near its right edge: the menu still
   opens inside the window.
3. [ ] Press `Git flow` twice: the menu opens, then closes and stays closed (no flicker open
   again), and the focus is on the button. A third press opens it again.
4. [ ] Right-click `topic` in the left panel, then press `Git flow`: the reference menu closes
   and the `Git flow` menu opens.
5. [ ] Open `~/gf-smoke/detached` and `~/gf-smoke/empty` in two more tabs. Back in `work`,
   open the `Git flow` menu, then switch to the `detached` tab with its keyboard shortcut: the
   menu is gone; nothing is left floating over the other tab. Switch back: no menu is open.
6. [ ] In the `empty` tab, press `Git flow` with the keyboard (Tab to it, then Space): the menu's
   only line `Set up git flow…` is greyed out, its tip says `Make a first commit before setting up
   git flow.`, and the focus is on the menu box (nothing in it is enabled). With VoiceOver the
   reason is read from the tip. In `work`, opening the menu by keyboard puts the focus on its first
   enabled line.
7. [ ] With VoiceOver on, move to the button: it reads as "Git flow, menu pop-up button" with its
   expanded state; the open menu reads as "Git flow, menu". VoiceOver off.
8. [ ] In the `detached` tab (HEAD detached, neither `main` nor `master`), choose `Set up git
   flow…`: the production branch offered is `trunk`, and the list has only `trunk` and `topic`.
   Press Cancel.
9. [ ] Back in `work`, choose `Set up git flow…`. A dialog `Set up git flow`: `Production
   branch` (`main`), `Development branch` (`develop`) with the note `develop does not exist
   yet: it is created from main.` under it (it wraps when long), a `Prefixes` group (`feature/`,
   `release/`, `hotfix/`, an empty `Version tag`), then `Cancel` and `Set up git flow`. With
   VoiceOver the note is read as the development field's description.
10. [ ] Type `main` in `Development branch`: under it, in the danger colour, `The production and
   development branches must be two different branches.`, and the button is greyed out. Put
   `develop` back. Empty `Release`: `A prefix cannot be empty.` Put `release/` back. Type `-x/`
   in `Feature` and press `Set up git flow`: the core's refusal shows under the form, in the
   danger colour, and the dialog stays open. Put `feature/` back.
11. [ ] Cancel while `Creating develop` runs. In a terminal make branch creation slow:
    `printf '#!/bin/sh\nsleep 5\n' > ~/gf-smoke/work/.git/hooks/reference-transaction && chmod +x
    ~/gf-smoke/work/.git/hooks/reference-transaction`. Press `Set up git flow`, and while the
    band says `Creating develop…` press Cancel. The dialog closes. When the band is gone,
    `develop` exists under `LOCAL`, but git flow is not set up: the `Git flow` menu still says
    `Set up git flow…`. Undo creating `develop` with Cmd+Z.
12. [ ] A late failure is a notice: `printf '#!/bin/sh\nsleep 5\nexit 1\n' >
    ~/gf-smoke/work/.git/hooks/reference-transaction`. Press `Set up git flow…`, then `Set up git
    flow`, then Cancel at once. When the five seconds are up the failure of creating `develop`
    appears as a notice. Then remove the hook: `rm ~/gf-smoke/work/.git/hooks/reference-transaction`.
13. [ ] Choose `Set up git flow…` and press `Set up git flow`. `develop` is created (you stay on
    `main`), and `main` then `develop` appear first under `LOCAL` with `1` and `2`; in the graph
    they take the two leftmost lanes.
14. [ ] In a terminal: `git -C ~/gf-smoke/work config --get-regexp ^gitflow`. It lists
    `gitflow.branch.master main`, `gitflow.branch.develop develop`, the feature, release, hotfix
    and versiontag prefixes, and `gitflow.prefix.bugfix bugfix/`, `gitflow.prefix.support
    support/`.
15. [ ] Press Cmd+Z: the undo dialog offers undoing the creation of `develop` and says set up
    itself cannot be undone (`Cannot be undone here: change it in Git flow settings.`). Undo it:
    `develop` is gone, and the `Git flow` menu reads `Git flow names a branch that does not
    exist: develop` (greyed out, read as dimmed by VoiceOver) and `Git flow settings…`.
16. [ ] Choose `Git flow settings…`: the dialog is `Git flow settings` with the button `Save`,
    the fields as you set them. Press `Save`: `develop` is created again and the menu shows the
    starts.

## 2. Start

1. [ ] `Git flow` menu: `Start a feature…`, `Start a release…`, `Start a hotfix…`, a separator,
   `Git flow settings…`. Choose `Start a feature…`: the dialog `Start a feature` has the focus in
   `Name`. Type `login`: under the field, `feature/login, from develop`; VoiceOver reads it as
   the field's description. Press `Start feature`: you are on `feature/login`, one receipt in the
   status bar.
2. [ ] Start a feature `login` again: under the field `A branch named feature/login exists.`,
   button greyed out. Cancel.
3. [ ] Start a release `1.4.0`: `release/1.4.0, from develop`; press `Start release`. Then
   choose `Start a release…` again: before anything is typed, `Finish release/1.4.0 first: git
   flow keeps one release open at a time.` Cancel.
4. [ ] Start a feature named `bad..name`: the core's refusal shows under the field; change the
   name and it goes. Cancel.
5. [ ] In a terminal, give `develop` an upstream that is ahead:
   `cd ~/gf-smoke/work && git push -q -u origin develop && git switch -q develop && git commit -q
   --allow-empty -m ahead && git push -q && git reset -q --hard HEAD~1 && git switch -q
   release/1.4.0 && git fetch -q`. Choose `Start a feature…`: `develop is 1 commit behind
   origin/develop. Pull it first if this should start from the newest develop.`, said, not
   refused. Cancel. Then `git -C ~/gf-smoke/work branch -f develop origin/develop` (develop
   is not checked out, so this only moves it).

## 3. Finish a feature

1. [ ] Right-click `feature/login`: before the priority entries, behind a separator, `Finish
   feature login…`. Choose it. The dialog `Finish feature login` lists, numbered: `1. Switch to
   develop`, `2. Merge feature/login into develop`, `3. Delete feature/login`; then `Each is a
   step of its own and can be undone on its own. Every merge here makes a merge commit. Nothing
   is pushed.`; `Cancel` and `Finish feature`. The focus is on `Finish feature`.
2. [ ] Make a change to `notes.txt` in an editor (do not commit it). The dialog says `Commit or
   stash your changes first.` and `Finish feature` greys out; the menu entry is greyed out with
   that tip. Undo the change in the editor: both come back.
3. [ ] Press `Finish feature`. The dialog closes; the band shows each step as it runs. Three
   receipts land, one per step, each in the timeline. A notice: `Finished feature login. Not
   pushed: develop.` The graph shows the merge commit as a bump on `develop`'s line.

## 4. Finish a release

1. [ ] Commit something on `release/1.4.0` in a terminal: `cd ~/gf-smoke/work && git switch -q
   release/1.4.0 && printf 'version 1.4\n' > notes.txt && git commit -qam "Release 1.4"`.
2. [ ] The `Git flow` menu now has `Finish release 1.4.0…` after the separator, before `Git flow
   settings…`. Choose it. The list is the six steps: `Switch to main`, `Merge release/1.4.0 into
   main`, `Tag main as 1.4.0` with a `Message` field beside it (`Release 1.4.0`, focused),
   `Switch to develop`, `Merge release/1.4.0 into develop`, `Delete release/1.4.0`.
3. [ ] Empty the message: under it `A tag needs a message.`, the button greyed out. Type a
   message whose first line begins with `#`: `# 1.4.0`, a blank line, `Spring release`.
4. [ ] Make the steps slow so you can watch them: `printf '#!/bin/sh\nsleep 1\n' >
   ~/gf-smoke/work/.git/hooks/reference-transaction && chmod +x
   ~/gf-smoke/work/.git/hooks/reference-transaction`. Press `Finish release`. While it runs,
   the band's text changes with each step (`Switching to main…`, `Merging release/1.4.0…`,
   `Tagging main as 1.4.0…`, …) and never disappears until the last step has ended; the
   toolbar's writes and the palette's stay greyed out the whole time, also between two steps.
   Six receipts land, one per step.
5. [ ] The end notice: `Finished release 1.4.0. Not pushed: main, develop, tag 1.4.0.` Remove
   the hook: `rm ~/gf-smoke/work/.git/hooks/reference-transaction`.
6. [ ] In the graph both merges are bumps on their lines (`main`'s and `develop`'s), and the
   tag `1.4.0` is on `main`'s merge commit. You are on `develop`; `release/1.4.0` is gone.
7. [ ] In a terminal: `git -C ~/gf-smoke/work cat-file -p 1.4.0`. It is an annotated tag
   (`object`, `type commit`, `tag 1.4.0`, `tagger`), and its message is exactly `# 1.4.0`, a
   blank line, `Spring release`: the `#` line is kept.
8. [ ] The finish dialog follows the repository. Start a feature `x`, open `Finish feature x…`
   and keep it open; in a terminal `git -C ~/gf-smoke/work branch -m feature/x feature/y`: the
   dialog goes away. Open `Finish feature y…` and keep it open; in a terminal `cd
   ~/gf-smoke/work && git switch -q develop && git merge -q --no-ff --no-edit feature/y`: the
   list drops the merge and says `Already done: merged into develop.` Cancel.

## 5. A finish that stops on a conflict, carried on

1. [ ] Start a hotfix `1.4.1` (from `main`). In a terminal: `cd ~/gf-smoke/work &&
   printf 'version 1.4.1\n' > notes.txt && git commit -qam "Hotfix" && git switch -q main &&
   printf 'version 1.4 final\n' > notes.txt && git commit -qam "On main" && git switch -q
   hotfix/1.4.1`.
2. [ ] Right-click `hotfix/1.4.1`, `Finish hotfix 1.4.1…`. The tag's message is `Hotfix 1.4.1`.
   Press `Finish hotfix`. It switches to `main`, then the merge stops with a conflict: the
   conflict banner shows as for any merge. One notice stays (it does not leave by itself):
   `Finishing hotfix 1.4.1 stopped at step 2 of 6: Merge hotfix/1.4.1 into main. When that is
   sorted out, finish it again: it carries on from there.` with the button `Finish hotfix
   1.4.1…`. Nothing after the merge ran: no tag `1.4.1`.
3. [ ] Resolve the conflict (take either side) and continue the merge, so the merge commit is
   made.
4. [ ] Switch to the `detached` tab. Press the notice's `Finish hotfix 1.4.1…`: the `work` tab
   is shown and the finish dialog opens there. The list is shorter: `Tag main as 1.4.1`,
   `Switch to develop`, `Merge hotfix/1.4.1 into develop`, `Delete hotfix/1.4.1`, and under it
   `Already done: merged into main.` There is no second merge into `main`.
5. [ ] Press `Finish hotfix`. Four receipts; the end notice `Finished hotfix 1.4.1. Not pushed:
   main, develop, tag 1.4.1.`

## 6. Undo after a finish, step by step

1. [ ] Right after section 5, press Cmd+Z: the undo dialog offers undoing `Delete branch
   hotfix/1.4.1`. Undo it: the branch is back.
2. [ ] Cmd+Z again: undoes the merge into `develop` (its merge commit goes). Again: the switch to
   `develop` (you are on `main`). Again: the tag `1.4.1` is deleted. Each is its own receipt
   and its own line in the timeline.
3. [ ] The `Finish hotfix 1.4.1…` dialog now lists the tag again, then the switch, the merge
   into `develop` and the delete.

## 7. Push tag

1. [ ] Right-click the tag `1.4.0` in the left panel: after `Check out 1.4.0`, behind a separator,
   `Push tag 1.4.0`. Choose it: the progress toast shows the push, the band says `Pushing tag
   1.4.0…`, and it ends with a receipt.
2. [ ] In a terminal: `git -C ~/gf-smoke/remote.git tag`: it lists `1.4.0`.
3. [ ] Press Cmd+Z: the undo dialog says the push cannot be undone (it left this machine), and
   nothing before it can be undone from here.
4. [ ] Press Cmd+K, type `push a tag`, choose `Push a tag…`: step two is `Push: choose a tag`,
   listing the tags. Choose `1.4.0`: it ends without a failure (the remote has it already).
5. [ ] In the `detached` tab (no remote): the tag menu's `Push tag NAME` (make a tag in a
   terminal: `git -C ~/gf-smoke/detached tag t1 trunk`) is greyed out with the tip `Add a remote
   first: the plus beside REMOTE`, and so is `Push a tag…` in the palette.
6. [ ] Make the remote refuse a tag: `git -C ~/gf-smoke/work tag -f 1.4.0 develop` (moves the
   local tag), then `Push tag 1.4.0`: the notice begins `The remote refused tag 1.4.0: ` and
   gives Git's words. Nothing is forced.

## 8. With the `git flow` tool, if installed

Skip this section if `command -v git-flow` prints nothing.

1. [ ] In a terminal: `mkdir ~/gf-smoke/tool && cd ~/gf-smoke/tool && git init -q -b main &&
   git config user.name "Smoke Test" && git config user.email "smoke@example.invalid" && git
   commit -q --allow-empty -m one && git flow init -d`. Open `~/gf-smoke/tool` in memegit: the
   `Git flow` menu shows the starts (it is set up for the app) and `Git flow settings…` shows
   the tool's branches and prefixes.
2. [ ] Start a feature `a` in memegit, then in the terminal `git flow feature finish a`: the
   tool finishes it, and memegit's panel shows `feature/a` gone.

## 9. Gates

- [ ] `npm run check` exits 0, with no output beyond the two known lines (`…/graph-history-3000
  already exists, skipping` and `sh: memegit-no-such-filter-program: command not found`).

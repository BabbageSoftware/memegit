# Milestone 14 smoke check: git flow

This checks what only the real window shows of git flow: the `Git flow` button and its menu,
set up and its settings, starting a feature, a release and a hotfix, finishing each as a chain
of steps (one that stops on a conflict and is carried on), undo after a finish, and `Push tag
NAME`. It takes about an hour. Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

Each step is one thing to do and one thing to see. Do the sections in order: each starts
from where the one before it left the repository.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- VoiceOver (Cmd+F5) for the steps that name it.
- Your own Git identity (`user.name`, `user.email`): what GitPerseus commits and tags in this
  walk (the merge commits, the tags) follows your Git settings, as any commit you make in the
  app does.
- Repositories made for this session, in a folder of their own. Copy these lines into
  Terminal as they are. They stop without touching anything if `~/gf-smoke` exists already
  (remove it first, or move it away). They also make `~/gf-smoke/g`, a `git` that commits
  as "Smoke Test" with no signing and no hooks: the terminal lines of this list use it, so
  their commits do not depend on your global settings (`remote.git` runs no hooks either). The
  only push goes to the bare `remote.git` made here; nothing else is pushed anywhere.

  ```sh
  if [ -e ~/gf-smoke ]; then echo "~/gf-smoke exists: remove it first"; else
  mkdir ~/gf-smoke && cd ~/gf-smoke &&
  printf '#!/bin/sh\nexec git -c user.name="Smoke Test" -c user.email=smoke@example.invalid -c commit.gpgsign=false -c tag.gpgsign=false -c core.hooksPath=/dev/null "$@"\n' > g &&
  chmod +x g &&
  ./g init -q --bare -b main remote.git && ./g -C remote.git config core.hooksPath /dev/null &&
  ./g clone -q remote.git work 2>/dev/null && cd work && ../g symbolic-ref HEAD refs/heads/main &&
  printf 'version 1.3\n' > notes.txt && ../g add notes.txt && ../g commit -qm "First" &&
  ../g push -q origin main &&
  ../g branch topic &&
  cd .. && ./g init -q -b trunk detached && cd detached &&
  ../g commit -q --allow-empty -m one && ../g branch topic && ../g switch -q --detach &&
  cd .. && ./g init -q -b main empty &&
  echo "ready: ~/gf-smoke/work, ~/gf-smoke/detached and ~/gf-smoke/empty"; fi
  ```

  `work` is a clone of `remote.git` holding `main` (pushed, so `origin/main` is there) and a
  plain branch `topic`, both at the commit `First`; git flow is not set up. `detached` has the
  branches `trunk` and `topic`, neither `main` nor `master`, and HEAD detached. `empty` has no
  commit yet.

- Some steps slow GitPerseus's branch updates down with a `reference-transaction` hook in
  `work`'s own `.git/hooks`, to watch something that is otherwise too quick. If your Git sets
  `core.hooksPath` globally, Git does not run that hook: skip the parts that use it.
- When you are done: `rm -rf ~/gf-smoke`.

## 1. Set up

1. [ ] Open `~/gf-smoke/work`. The toolbar has a `Git flow` button between `Branch` and
   `Stash`, its icon readable at its size and in the weight of its neighbours, in the light and
   the dark theme. Its caption `Git flow` fits under the icon without crowding.
2. [ ] Press `Git flow`: a menu opens directly under the button, its left edge on the button's,
   holding only `Set up git flow…`, with the focus on it. Escape closes it and the focus is back
   on the button. Make the window narrow so the button is near its right edge: the menu still
   opens inside the window.
3. [ ] Press `Git flow`, then click the graph: the menu closes.
4. [ ] Press `Git flow` twice: the menu opens, then closes and stays closed (no flicker open
   again), and the focus is on the button. A third press opens it again; Escape.
5. [ ] Right-click `topic` in the left panel, then press `Git flow`: the reference menu closes
   and the `Git flow` menu opens. Escape.
6. [ ] Open `~/gf-smoke/detached` and `~/gf-smoke/empty` in two more tabs. Back in `work`,
   open the `Git flow` menu, then switch to the `detached` tab with its keyboard shortcut: the
   menu is gone; nothing is left floating over the other tab. Switch back: no menu is open.
7. [ ] In the `empty` tab, press `Git flow` with the keyboard (Tab to it, then Space): the menu's
   only line `Set up git flow…` is greyed out, its tip says `Make a first commit before setting up
   git flow.`, and the focus is on the menu box (nothing in it is enabled). With VoiceOver the
   reason is read from the tip. In `work`, opening the menu by keyboard puts the focus on its first
   enabled line.
8. [ ] With VoiceOver on, move to the button: it reads as "Git flow, menu pop-up button" with its
   expanded state; the open menu reads as "Git flow, menu". VoiceOver off.
9. [ ] In the `detached` tab (HEAD detached, neither `main` nor `master`), choose `Set up git
   flow…`. The production branch offered is `trunk`, and the list has only `trunk` and
   `topic`. Press Cancel: the focus is back on the `Git flow` button.
10. [ ] Back in `work`, open the `Git flow` menu with the keyboard (Tab to the button, then
    Space) and press Return on `Set up git flow…`: the menu closes, the dialog opens and the
    focus is in `Production branch`. Press Escape: the dialog closes and the focus is on the
    `Git flow` button.
11. [ ] Choose `Set up git flow…`. A dialog `Set up git flow`: `Production branch` (`main`),
    `Development branch` (`develop`) with the note `develop does not exist yet: it is created
    from main.` under it (it wraps when long), a `Prefixes` group (`feature/`, `release/`,
    `hotfix/`, an empty `Version tag`), then `Cancel` and `Set up git flow`. With VoiceOver the
    note is read as the development field's description.
12. [ ] Type `main` in `Development branch`: under it, in the danger colour, `The production and
    development branches must be two different branches.`, and the button is greyed out. Put
    `develop` back. Empty `Release`: `A prefix cannot be empty.` Put `release/` back.
13. [ ] A refused setting creates nothing. Type `-x/` in `Feature` and press `Set up git flow`:
    under the form, in the danger colour, `“-x/” cannot be the prefix of feature branches.`, and
    the dialog stays open. Under `LOCAL` in the left panel there is still no `develop`, and no
    new receipt appeared in the status bar (`Show operation log`: the timeline has no new
    line). Put `feature/` back and press Cancel.
14. [ ] A branch named under a prefix is refused. In a terminal: `~/gf-smoke/g -C
    ~/gf-smoke/work branch release/prod`. Choose `Set up git flow…`, pick `release/prod` as
    `Production branch` and press `Set up git flow`: under the form `The production branch
    cannot begin with the release prefix.`; no `develop` appeared under `LOCAL`. Pick `main`
    again, type `feature/next` in `Development branch` and press `Set up git flow`: `The
    development branch cannot begin with the feature prefix.`, and no `feature/next` appeared.
    Put `develop` back and press Cancel. Then remove the branch: `~/gf-smoke/g -C
    ~/gf-smoke/work branch -D release/prod`.
15. [ ] Cancel while `Creating develop` runs. In a terminal make branch updates slow:
    `printf '#!/bin/sh\n[ "$1" = committed ] && sleep 5\nexit 0\n' >
    ~/gf-smoke/work/.git/hooks/reference-transaction && chmod +x
    ~/gf-smoke/work/.git/hooks/reference-transaction` (each branch update now takes five
    seconds more). Choose `Set up git flow…`, press `Set up git flow`, and while the status bar's running item says
    `Creating develop` press Cancel. The dialog closes at once; the running item stays until the
    branch is made. When it is gone, `develop` exists under `LOCAL`, but git flow is not
    set up: the `Git flow` menu still says `Set up git flow…`.
16. [ ] Press Cmd+Z and undo `Create branch develop`. The hook is still there, so the status bar's running item
    says it is undoing `Create branch develop` for about five seconds, and the toolbar's
    buttons are dimmed meanwhile; then it is gone and so is `develop` under `LOCAL`.
17. [ ] A running write dims the button. With the hook still there, open the `Git flow` menu,
    press Cmd+K and run `Switch to…`, `topic`. While the status bar's running item says `Switching to topic`: if
    the `Git flow` menu is still open, its line is greyed out with the tip `Wait for “Switching
    to topic” to finish`; the button itself is dimmed with that tip and does not open. When the
    running item is gone, switch back to `main` the same way.
18. [ ] A late failure is a notice: `printf '#!/bin/sh\nif [ "$1" = prepared ]; then sleep 5;
    exit 1; fi\n' > ~/gf-smoke/work/.git/hooks/reference-transaction` (branch updates now wait
    five seconds, then fail). Choose `Set up git flow…`, press `Set up git flow`, and while the
    status bar's running item says `Creating develop` press Cancel. When the five seconds are up the failure of
    creating `develop` appears as a notice, and there is no `develop` under `LOCAL`. Then
    remove the hook: `rm ~/gf-smoke/work/.git/hooks/reference-transaction`.
19. [ ] Choose `Set up git flow…` and press `Set up git flow`. `develop` is created (you stay on
    `main`), and `main` then `develop` appear first under `LOCAL` with `1` and `2`; in the graph
    they take the two leftmost lanes.
20. [ ] In a terminal: `~/gf-smoke/g -C ~/gf-smoke/work config --local --get-regexp ^gitflow`.
    It lists `gitflow.branch.master main`, `gitflow.branch.develop develop`, the feature,
    release, hotfix and versiontag prefixes, and `gitflow.prefix.bugfix bugfix/`,
    `gitflow.prefix.support support/`.
21. [ ] Press Cmd+Z: the undo dialog offers `Create branch develop`, not the set up; in the
    timeline (`Show operation log`), `Set up git flow` says it cannot be undone: change it in Git
    flow settings. Undo `Create branch develop`: `develop` is gone, and the `Git flow` menu reads
    `Git flow names a branch that does not exist: develop` (greyed out, read as dimmed by
    VoiceOver) and `Git flow settings…`.
22. [ ] Choose `Git flow settings…`: the dialog is `Git flow settings` with the button `Save`,
    the fields as you set them. Press `Save`: `develop` is created again (at `First`), `main`
    and `develop` are still `1` and `2` under `LOCAL`, and the menu shows the starts.

## 2. Start

1. [ ] `Git flow` menu: `Start a feature…`, `Start a release…`, `Start a hotfix…`, a separator,
   `Git flow settings…` (no `Finish …`: `main` is not a flow branch). Choose `Start a
   feature…`: the dialog `Start a feature` has the focus in `Name`. Type `login`: under the
   field, `feature/login, from develop`; VoiceOver reads it as the field's description. Press
   `Start feature`: you are on `feature/login`, one receipt in the status bar.
2. [ ] Start a feature `login` again: under the field `A branch named feature/login exists.`,
   button greyed out. Cancel.
3. [ ] Start a release `1.4.0`: `release/1.4.0, from develop`; press `Start release`: you are on
   `release/1.4.0`. Then choose `Start a release…` again: before anything is typed, `Finish
   release/1.4.0 first: git flow keeps one release open at a time.` Cancel.
4. [ ] Start a feature named `bad..name`: the core's refusal shows under the field; change the
   name and it goes. Cancel.
5. [ ] In a terminal, give `develop` an upstream that is one commit ahead of it:
   `cd ~/gf-smoke/work && ../g push -q -u origin develop && ../g switch -q develop &&
   ../g commit -q --allow-empty -m ahead && ../g push -q && ../g reset -q --hard HEAD~1 &&
   ../g switch -q release/1.4.0`. Choose `Start a feature…`: `develop is 1 commit behind
   origin/develop. Pull it first if this should start from the newest develop.`, said, not
   refused; with VoiceOver it is read as the `Name` field's description. Cancel.
6. [ ] Bring `develop` up to its upstream: `~/gf-smoke/g -C ~/gf-smoke/work branch -f develop
   origin/develop` (`develop` is not checked out, so this only moves it). `develop` is now at
   `ahead`; `feature/login` has no commit of its own, so `develop` already contains it.
7. [ ] Press Cmd+K and type `git flow`. Each row shows on its right the command its dialog
   runs: `Git flow: settings…` `git config --local --replace-all -- <key> <value>`, each of the
   three starts `git switch --create <name> --end-of-options <start>`; `Git flow: finish a
   branch…` shows none (a finish is several steps, each with its own command). Press Escape.

## 3. Finish a feature

`feature/login` is already contained in `develop` (section 2 step 6): its finish has nothing
to merge. Then a feature with a commit of its own is finished with its merge.

1. [ ] Right-click `feature/login` (you are on `release/1.4.0`): before the priority entries,
   behind a separator, `Finish feature login…`. Note where the focus is (on `feature/login`'s
   line). Choose it: `Finish feature login` lists, numbered: `1. Switch to develop`, `2. Delete feature/login`;
   under them `Already done: merged into develop.`, then `Each is a step of its own and can be
   undone on its own. Every merge here makes a merge commit. Nothing is pushed.`; `Cancel` and
   `Finish feature`. The focus is on `Finish feature`.
2. [ ] Press Cancel: the focus is back where it was. Open it again and press Escape: the same.
3. [ ] Open it again and press `Finish feature`. Two receipts (`Switch to develop`, `Delete
   branch feature/login`); the notice `Finished feature login. Not pushed: develop.` No merge
   commit was made: `develop` is still at `ahead`.
4. [ ] Start a feature `search` (you are on `feature/search`). Give it a commit:
   `cd ~/gf-smoke/work && printf 'search\n' > search.txt && ../g add search.txt && ../g commit -qm
   "Search"`.
5. [ ] Right-click `feature/search`, `Finish feature search…`: `1. Switch to develop`, `2. Merge
   feature/search into develop`, `3. Delete feature/search`, and no `Already done` line.
6. [ ] Make a change to `notes.txt` in an editor and save it (do not commit it). The dialog says
   `Commit or stash your changes first.` and `Finish feature` greys out. Undo the change in the
   editor and save, the dialog still open: the sentence goes and `Finish feature` is enabled
   again. Make the change once more and press Cancel: the menu entry is greyed out with that
   tip. Undo the change and save: the entry is enabled again; open `Finish feature search…`.
7. [ ] Press `Finish feature`. The dialog closes; the status bar's running item shows each step as it runs. Three
   receipts land, one per step, each in the timeline. The notice: `Finished feature search. Not
   pushed: develop.` The graph shows the merge commit as a bump on `develop`'s line, even though
   a fast-forward was possible.

## 4. Finish a release

1. [ ] Commit something on `release/1.4.0` in a terminal: `cd ~/gf-smoke/work && ../g switch -q
   release/1.4.0 && printf 'version 1.4\n' > notes.txt && ../g commit -qam "Release 1.4"`.
2. [ ] The `Git flow` menu now has `Finish release 1.4.0…` after the separator, before `Git flow
   settings…`. Choose it. The list is the six steps: `Switch to main`, `Merge release/1.4.0 into
   main`, `Tag main as 1.4.0` with a `Message` field beside it (`Release 1.4.0`, focused),
   `Switch to develop`, `Merge release/1.4.0 into develop`, `Delete release/1.4.0`.
3. [ ] Empty the message: under it `A tag needs a message.`, the button greyed out. Type a
   message whose first line begins with `#`: `# 1.4.0`, a blank line, `Spring release`. The
   tag is made with your Git settings: if you sign tags, you will be asked for your key.
4. [ ] Make the steps slow so you can watch them: `printf '#!/bin/sh\n[ "$1" = committed ] &&
   sleep 1\nexit 0\n' >
   ~/gf-smoke/work/.git/hooks/reference-transaction && chmod +x
   ~/gf-smoke/work/.git/hooks/reference-transaction`. Press `Finish release`. While it runs,
   the status bar's running item changes with each step (`Switching to main`, `Merging release/1.4.0`,
   `Tagging main as 1.4.0`, …) and never disappears until the last step has ended; the
   toolbar's writes and the palette's stay greyed out the whole time, also between two steps.
   While it runs, click the `work` tab's close button: the confirmation says, for the step
   running then, `“Merging release/1.4.0” has not finished; its result will not be shown. The
   finish stops there.` Press Cancel in it: the tab stays and the finish goes on. Six receipts
   land, one per step.
5. [ ] The end notice: `Finished release 1.4.0. Not pushed: main, develop, tag 1.4.0.` Remove
   the hook: `rm ~/gf-smoke/work/.git/hooks/reference-transaction`.
6. [ ] In the graph both merges are bumps on their lines (`main`'s and `develop`'s), and the
   tag `1.4.0` is on `main`'s merge commit. You are on `develop`; `release/1.4.0` is gone.
7. [ ] In a terminal: `git -C ~/gf-smoke/work cat-file -p 1.4.0`. It is an annotated tag
   (`object`, `type commit`, `tag 1.4.0`, `tagger`), and its message is exactly `# 1.4.0`, a
   blank line, `Spring release` (and a signature, if you sign tags): the `#` line is kept.
8. [ ] The finish dialog follows the repository. Start a feature `x` and give it a commit:
   `cd ~/gf-smoke/work && printf 'x\n' > x.txt && ../g add x.txt && ../g commit -qm "X"`. Open
   `Finish feature x…` (three steps) and keep it open; in a terminal `~/gf-smoke/g -C
   ~/gf-smoke/work branch -m feature/x feature/y`: the dialog goes away.
9. [ ] Open `Finish feature y…` and keep it open; in a terminal `cd ~/gf-smoke/work && ../g switch
   -q develop && ../g merge -q --no-ff --no-edit feature/y`. The list becomes `1. Delete
   feature/y` (you are on `develop` now, and it contains `feature/y`), with `Already done: merged
   into develop.` Press `Finish feature`: one receipt, and `Finished feature y. Not pushed:
   develop.`

## 5. A finish that stops on a conflict, carried on

1. [ ] Start a hotfix `1.4.1` (from `main`; you are on `hotfix/1.4.1`). In a terminal: `cd
   ~/gf-smoke/work && printf 'version 1.4.1\n' > notes.txt && ../g commit -qam "Hotfix" && ../g
   switch -q main && printf 'version 1.4 final\n' > notes.txt && ../g commit -qam "On main" &&
   ../g switch -q hotfix/1.4.1`.
2. [ ] Right-click `hotfix/1.4.1`, `Finish hotfix 1.4.1…`: six steps, and the tag's message is
   `Hotfix 1.4.1`. Press `Finish hotfix`. It switches to `main`, then the merge stops with a
   conflict in `notes.txt`: the conflict banner shows as for any merge. One notice stays (it
   does not leave by itself): `Finishing hotfix 1.4.1 stopped at step 2 of 6: Merge hotfix/1.4.1
   into main. When that is sorted out, finish it again: it carries on from there.` with the
   button `Finish hotfix 1.4.1…`. Nothing after the merge ran: no tag `1.4.1`.
3. [ ] Resolve the conflict (take either side) and continue the merge, so the merge commit is
   made.
4. [ ] Switch to the `detached` tab. Press the notice's `Finish hotfix 1.4.1…`: the `work` tab
   is shown and the finish dialog opens there. The list is shorter (you are on `main` already):
   `1. Tag main as 1.4.1`, `2. Switch to develop`, `3. Merge hotfix/1.4.1 into develop`, `4.
   Delete hotfix/1.4.1`, and under it `Already done: merged into main.` There is no second merge
   into `main`.
5. [ ] Press `Finish hotfix`. Four receipts, the merge into `develop` without a conflict; the
   end notice `Finished hotfix 1.4.1. Not pushed: main, develop, tag 1.4.1.`

## 6. Undo after a finish, step by step

1. [ ] Right after section 5, press Cmd+Z: the undo dialog offers `Delete branch
   hotfix/1.4.1`. Undo it: the branch is back.
2. [ ] Cmd+Z again offers `Merge hotfix/1.4.1 into develop`: undo it (its merge commit goes).
   Again: `Switch to develop` (you are back on `main`). Again: `Tag main as 1.4.1` (the tag is
   deleted). Each undo is its own receipt and its own line in the timeline.
3. [ ] Right-click `hotfix/1.4.1`, `Finish hotfix 1.4.1…`: it lists `Tag main as 1.4.1`, `Switch
   to develop`, `Merge hotfix/1.4.1 into develop`, `Delete hotfix/1.4.1` again, with `Already
   done: merged into main.` Cancel.

## 7. Push tag

1. [ ] Right-click the tag `1.4.0` in the left panel: after `Check out 1.4.0`, behind a separator,
   `Push tag 1.4.0`. Choose it: the left end of the status bar says `Pushing tag
   1.4.0` with Git's phase, and it ends with a receipt.
2. [ ] In a terminal: `git -C ~/gf-smoke/remote.git tag`: it lists `1.4.0`.
3. [ ] Press Cmd+Z: the undo dialog says `Everything before the push is published; undo stops
   here.`; in the timeline the push says it left this machine.
4. [ ] Press Cmd+K, type `push a tag`, choose `Push a tag…`: step two is `Push: choose a tag`,
   listing the tags. Choose `1.4.0`: it ends without a failure (the remote has it already).
5. [ ] In the `detached` tab (no remote), make a tag in a terminal: `~/gf-smoke/g -C
   ~/gf-smoke/detached tag t1 trunk`. Its menu's `Push tag t1` is greyed out with the tip `Add a
   remote first: the plus beside REMOTE`, and so is `Push a tag…` in the palette.
6. [ ] Make the remote refuse a tag: `~/gf-smoke/g -C ~/gf-smoke/work tag -f 1.4.0 develop`
   (moves the local tag), then `Push tag 1.4.0`: the notice begins `The remote refused tag 1.4.0: `
   and gives Git's words. Nothing is forced: `remote.git`'s `1.4.0` is where it was.

## 8. With the `git flow` tool, if installed

Skip this section if `command -v git-flow` prints nothing.

1. [ ] In a terminal: `mkdir ~/gf-smoke/tool && cd ~/gf-smoke/tool && ../g init -q -b main &&
   ../g commit -q --allow-empty -m one && git flow init -d`. Open `~/gf-smoke/tool` in GitPerseus:
   the `Git flow` menu shows the starts (it is set up for the app) and `Git flow settings…` shows
   the tool's branches and prefixes.
2. [ ] Start a feature `a` in GitPerseus, then in the terminal `git flow feature finish a`: the
   tool finishes it, and GitPerseus's panel shows `feature/a` gone.

## 9. Gates

- [ ] `npm run check` exits 0, with no output beyond the two known lines (`…/graph-history-3000
  already exists, skipping` and `sh: perseus-no-such-filter-program: command not found`).

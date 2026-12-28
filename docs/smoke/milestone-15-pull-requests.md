# Milestone 15 smoke check: pull requests

This checks creating a pull request from the current branch (the entries that start it, the
dialog, its three pickers, the push before it, what follows) and the number chip in the top
bar, against a real repository on GitHub, in the real window. It takes about forty minutes.
Tick each box when you see what it describes. If something looks different, write down what
you saw next to the step.

Each step is one thing to do and one thing to see. This list contacts GitHub: it is run by
the owner only, never by a builder.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see `README.md`).
  Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a
  terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A throwaway repository of your own on GitHub, `smoke-pr`, with a `main` and a `develop`
  branch, at least two collaborators who can be assigned (a second account of yours will
  do), and labels `bug` and `🚀 ship it` (with the emoji). Clone it into a folder of its
  own:

  ```sh
  mkdir -p ~/perseus-smoke-15 && cd ~/perseus-smoke-15
  git clone git@github.com:YOU/smoke-pr.git && cd smoke-pr
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  ```

  Open `~/perseus-smoke-15/smoke-pr` in GitPerseus.
- For Part 1, step 3: a second GitHub account that signed in to GitPerseus before it asked
  for the `repo` permission, or the way to revoke and re-grant it (Settings, Applications
  on github.com).
- For Part 4, step 7: a repository of an organisation that restricts third-party
  applications and has not approved GitPerseus, cloned the same way.
- For Part 4, step 10 (optional): an account of an enterprise with managed users, whose
  login has the shape `name_shortcode`, and a repository of its enterprise.

At the end, delete the throwaway repository on GitHub and `~/perseus-smoke-15`.

## Part 1. Starting it

1. [ ] In Settings, GitHub, press `Disconnect` if connected. Close Settings. Open the
   palette (Cmd+K) and type `pull request`. **See** `Sign in to GitHub to create pull
   requests…` (not `Create pull request…`), without having chosen it. Choose it. **See** the
   `Connect to GitHub` dialog, and nothing else. Press `Cancel`.
2. [ ] Open Settings, GitHub, and connect from there. Close Settings. Open the palette
   and type `pull request`. **See** `Create pull request…`, without having chosen the
   entry since connecting.
3. [ ] Signed in with an account without the `repo` permission (see "You need"), open the
   palette and type `pull request`. **See** `Connect GitHub again to create pull
   requests…`, without having chosen it. Choose it. **See** the `Connect to GitHub` dialog
   (the same `Connect again` the Settings section offers). Connect again with the
   permission. **See** the palette's entry read `Create pull request…`.
4. [ ] Right-click `main` (the current branch) in the left panel. **See** `Create pull
   request…` after `Push main`. Right-click its label in the graph. **See** the same entry.
5. [ ] Right-click `develop` under the remote `origin`. **See** `Create pull request from
   main into develop…`. Right-click `origin/main`. **See** no pull request entry.
6. [ ] In Terminal, `git switch -c feature/smoke && git switch main`. Right-click
   `feature/smoke` in the left panel. **See** no pull request entry (it is on no remote).
7. [ ] In Terminal, `git switch --detach HEAD`. Open the palette, type `pull request`.
   **See** the entry disabled with `Check out a branch first.` In Terminal, `git switch main`.
8. [ ] Add a second remote whose address is not on GitHub (`git remote add other
   /tmp/x.git`) and make it the active remote. **See** the entry disabled with `The active
   remote is not a GitHub repository.` Make `origin` the active remote again and remove
   `other`.
9. [ ] Start a fetch and, while it runs, open the palette. **See** the entry disabled with
   the fetch's own reason (`Wait for “Fetching smoke-pr” to finish`).
10. [ ] Open the palette and the menus a few times. **See** no request to GitHub (Activity
    Monitor's Network tab for GitPerseus stays flat) until the entry is chosen.

## Part 2. The dialog

1. [ ] On `main`, in sync with `origin/main`, choose `Create pull request…`. **See** the
   dialog titled `Create pull request`: `From main`, `Into` with `develop` chosen (or the
   remote's default branch), `Title` filled with the newest commit's subject, an empty
   `Description`, `Reviewers`, `Assignees`, `Labels`, `Draft` unticked, no line above the
   buttons, and `Create pull request`. **See** the focus in Into's field, and no list open
   under it.
2. [ ] **See** `Loading…` under each picker briefly, then nothing. Click into Reviewers.
   **See** the collaborators listed, without your own login. Click into Assignees. **See**
   your own login listed.
3. [ ] In Reviewers type part of a login. **See** the list narrow. Press Down, then Enter.
   **See** a chip with that login and an `×`. Press Backspace in the empty field. **See** the
   chip go. Choose two, then press a chip's `×`. **See** only that chip go.
4. [ ] In Labels, **See** `bug` with a dot of its colour and `🚀 ship it` with its emoji,
   on one line each, as plain text. Choose `🚀 ship it`. **See** its chip with its dot.
5. [ ] Hover over every chip and list line. **See** no tip anywhere showing a label's name.
   **See** the default arrow pointer everywhere except in the text fields.
6. [ ] Empty the title. **See** the button disabled. Type a title back. Remove the chip in
   Into. **See** the button disabled. Choose `develop` again.
7. [ ] Turn the network off (Wi-Fi off) and open the dialog again. **See** `Could not load
   the reviewers.`, `Could not load the assignees.` and `Could not load the labels.`, each
   with `Try again`, and the button still enabled. Turn the network on and press each `Try
   again`. **See** `Loading…`, then the lists.
8. [ ] Open the dialog and, without clicking anything, press Escape once. **See** the
   dialog close. Open it again, click into Reviewers so its list shows, and press Escape.
   **See** the list close and the dialog stay. Press Escape again. **See** the dialog close.
   Open it again and press Tab many times. **See** the focus go round inside the dialog
   only, and no list open as the focus passes the pickers (a list opens on a click, on
   typing, or on Down).
9. [ ] Branch with a remote name of its own: `git switch -c local-x && git push -u origin
   local-x:remote-x`. Open the dialog. **See** under `local-x` the line `as remote-x on
   origin`. Close it and `git switch main`.

## Part 3. Creating

1. [ ] **A branch not yet on the remote.** `git switch -c smoke-new && git commit
   --allow-empty -m "Smoke new" -q`. Open the dialog. **See** `This branch is not on origin
   yet. It is pushed first.` and `Push and create pull request`. Choose a reviewer, an
   assignee and `bug`; type a description. Press the button. **See** the fields disabled,
   the button read `Pushing…` (and the left end of the status bar say `Pushing smoke-new` with
   Cancel), then `Creating…` with `Cancel` disabled. **See** the dialog close, a chip `#N`
   after the branch's name, and the notification `Pull request #N created.` with `Open on
   GitHub`.
2. [ ] Press `Open on GitHub`. **See** the pull request on github.com with the title,
   description, reviewer, assignee and `bug` as chosen. **See** the Operation log show
   `Create pull request smoke-new into develop` with `#N`, and a separate push entry.
3. [ ] **Ahead.** `git commit --allow-empty -m "One more" -q` on a branch already pushed
   (`git switch -c smoke-ahead && git push -u origin smoke-ahead -q && git commit
   --allow-empty -m "One more" -q`). Open the dialog. **See** `This branch is 1 commit ahead
   of origin/smoke-ahead. It is pushed first.` Make a second commit and reopen. **See** `2
   commits … They are pushed first.` Tick `Draft` and create. **See** the chip read `#N
   draft`.
4. [ ] **Diverged.** In Terminal make `origin/smoke-ahead` and the local branch differ
   (`git reset --hard HEAD~1 && git commit --allow-empty -m "Other" -q`). Open the dialog.
   **See** `This branch and origin/smoke-ahead have diverged. Pull or push it yourself
   first.` and the button disabled.
5. [ ] **Cancelling during the push.** On a new branch with a large commit (`git switch -c
   smoke-big && head -c 50000000 /dev/urandom > big.bin && git add big.bin && git commit -qm
   big`), open the dialog and press `Push and create pull request`. While it reads
   `Pushing…`, press `Cancel`. **See** the push stop, the dialog stay with every field as it
   was, the button read `Push and create pull request` again, and no error notice. **See**
   no pull request created on GitHub.
6. [ ] **Pressing twice.** On a branch ready to create, double-click the button quickly.
   **See** exactly one pull request on GitHub.
7. [ ] **Cmd+Enter.** Open the dialog on a branch ready to create and press Cmd+Enter in the
   description. **See** it create, as the button does. Then, on another branch ready to
   create, open the dialog, press Cmd+Enter, and while the button reads `Creating…` press
   Escape. **See** the dialog stay until the create ends.
8. [ ] **Switching branches.** Open the dialog on `smoke-ahead`, then in Terminal `git
   switch main`. Press the button. **See** `The branch or the remote changed. Open the
   dialog again.` and no chip for `main`.
9. [ ] **Closing the tab.** Start a create, and close the repository's tab while it reads
   `Creating…`. **See** nothing crash and the notification still arrive; reopen the
   repository and **See** the chip.
10. [ ] **A label with an emoji.** Create one with `🚀 ship it` chosen. **See** the label on
    GitHub, and no notification, tip, title or log entry with the label's name in it.
11. [ ] **Cancel just after the push.** The moment between the push ending and `Creating…`
    is too short to hit on purpose, so look for the rule instead. Repeat step 5 a few times
    on fresh branches, pressing `Cancel` as late as you can, just as the status bar's push
    finishes. Each time **See** one of these: the push stopped as in step 5; or the dialog
    back to `Push and create pull request` with no error notice, no pull request on GitHub,
    and the Operation log's `Create pull request …` entry reading `Cancelled. No pull
    request was created.`; or, when `Creating…` was already showing, `Cancel` disabled and
    the pull request created. A `Cancel` pressed in the instant after the core began the
    requests, before the dialog shows `Creating…`, is too late: the pull request is created
    (an accepted limit, see the design's Known limits).

## Part 4. Failures

1. [ ] **Already open.** Open the dialog again on `smoke-new` into `develop` and create.
   **See** `A pull request from smoke-new into develop is already open.` in the dialog, the
   fields as they were, and the chip still there.
2. [ ] **No commits apart.** On a branch at the same commit as `develop` (pushed), create
   into `develop`. **See** `BRANCH has no commits that develop lacks.`
3. [ ] **A target gone on GitHub.** Delete a branch on github.com without fetching, then
   create into it. **See** `NAME is not a branch on GitHub. Fetch, then choose again.`
4. [ ] **Drafts not taken.** On a private repository of a free account, tick `Draft` and
   create. **See** `This repository does not take draft pull requests. Untick Draft and try
   again.`
5. [ ] **Signed out meanwhile.** Revoke GitPerseus's access on github.com, then create.
   **See** `Sign in to GitHub again.`, and the palette entry then read `Sign in to GitHub to
   create pull requests…`.
6. [ ] **No network.** Turn Wi-Fi off after the dialog has loaded and press the button.
   **See** `Could not reach GitHub. Try again.` (or the push's own error when there was a
   push), and the dialog open with every field as it was.
7. [ ] **An organisation that has not approved GitPerseus.** In the organisation's repository
   (see "You need"), open the dialog. **See** the three lists fail with their sentences.
   Press the button. **See** `GitHub did not allow this. The repository's organization may
   need to approve GitPerseus, or your account may not have access.`
8. [ ] **Follow-ups that fail.** Choose as reviewer a collaborator, then remove their access
   on github.com before pressing the button. **See** the dialog close and `Pull request #N
   was created, but its reviewers could not be requested.` with `Open on GitHub`.
9. [ ] **A repository that moved.** On github.com, rename `smoke-pr` to `smoke-pr-moved`
   and leave the remote's address as it is. Open the dialog. **See** the three lists fail
   with their usual sentences. Press the button. **See** `This repository has moved on
   GitHub. Change the remote's address, then try again.` Press Fetch. **See** no chip and
   no notice from the chips. Rename it back on github.com.
10. [ ] **A login with `_` (optional, see "You need").** Sign in with the managed user's
    account. **See** Settings say `Connected as name_shortcode`. In its enterprise's
    repository open the dialog. **See** Reviewers and Assignees list the logins with `_`,
    and your own login absent from Reviewers. Create with one of them as reviewer. **See**
    `Pull request #N created.` and the reviewer requested on GitHub. If no such account is
    at hand, write "skipped" next to the step.

## Part 5. The chip

1. [ ] On `smoke-new`, **See** `#N` after the branch's name. Hover it. **See** `Open pull
   request #N on GitHub` and, on a second line, `into develop`. Click it. **See** the pull
   request in the browser. Tab to it and press Enter, then Space. **See** the same.
2. [ ] `git switch main` in Terminal. **See** the chip go at once (no chip of `smoke-new` on
   `main`). `git switch smoke-new`. **See** it come back.
3. [ ] Close the pull request on github.com, then press Fetch. **See** the chip go.
4. [ ] Open four pull requests from one branch into four targets. **See** three chips,
   lowest number first, then `+1`, which does nothing when clicked.
5. [ ] Disconnect in Settings. **See** no chip. Connect again. **See** the chips come back.

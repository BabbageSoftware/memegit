# Milestone 17 smoke check: pull requests in the left panel

This checks what only the real window and a real GitHub repository show of the
`PULL REQUESTS` section: when it appears, its lines and their state marks, the `Mine` /
`All` chooser, when the list is asked again, the menu (`Check out`, `Open on GitHub`,
`Merge…`, `Copy number`), the merge dialog, `More on GitHub…`, and `Into repository` when
creating a pull request from a fork. It takes about forty minutes. Tick each box when you
see what it describes. If something looks different, write down what you saw next to the
step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock,
  not from a terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A GitHub account that GitPerseus can sign in with (Settings → GitHub → `Connect…`).
- A throwaway repository on GitHub that you own and may delete afterwards, here called
  `YOU/perseus-smoke-17`, created empty on github.com (no README). A second account or a
  friend who can open one pull request on it helps with the `Mine` / `All` check, but
  you can skip that step.
- VoiceOver (Cmd+F5) for section 2.
- A throwaway folder made for this session. Copy these lines into Terminal as they are,
  with `YOU` replaced by your login. They set the repository's own `user.name` and
  `user.email`, so your global Git settings are not used or changed. They push over HTTPS
  with whatever your Git already uses for github.com. They touch nothing outside
  `~/Desktop/perseus-smoke-17` and that one repository.

  ```sh
  mkdir -p ~/Desktop/perseus-smoke-17 && cd ~/Desktop/perseus-smoke-17
  git init -q -b main work && cd work
  git config user.name "Smoke Me" && git config user.email me@example.com
  git remote add origin https://github.com/YOU/perseus-smoke-17.git
  echo one > a.txt && git add a.txt && git commit -qm "Start" && git push -q -u origin main
  for b in ready-one waiting-two draft-three; do
    git switch -q -c "$b" main
    echo "$b" > "$b.txt" && git add "$b.txt" && git commit -qm "Work on $b"
    git push -q -u origin "$b"
  done
  git switch -q main
  ```

  Then on github.com open three pull requests into `main`: from `ready-one` titled
  `Ready one`, from `waiting-two` titled `Waiting two` with a review asked of anyone, and
  from `draft-three` as a draft titled `Draft three`.

## 1. When the section shows

- [ ] Open `~/Desktop/perseus-smoke-17/work` in GitPerseus while signed out of GitHub
      (Settings → GitHub → `Disconnect` if needed). Under REMOTE there is a section
      `PULL REQUESTS` with one line: `Connect to GitHub to see pull requests`.
- [ ] Click that line: the Connect dialog opens. Sign in. The section lists the three
      pull requests without anything else being clicked.
- [ ] Open another repository whose remote is not on GitHub (for example a new folder
      made with `git init`): there is no `PULL REQUESTS` section.
- [ ] Back in the smoke repository, fold the section with its heading and open it again:
      the list stays and nothing flickers.

## 2. The lines

- [ ] Each line shows a mark, `#N`, the title, your login, and `draft` on `Draft three`.
      A long title ends with `…` and does not push the login off the line.
- [ ] The marks have three shapes: a tick in a ring (ready), a clock face (waiting), a
      cross (blocked). They are told apart without their colours (switch the theme in
      Settings and look again in both themes).
- [ ] Hover a line: the tip shows the title, then `ready-one into main` (its own head).
- [ ] With VoiceOver on, move to a line: it says `ready, #N, the title, your login`
      (`waiting` / `blocked`, and `draft` where it is one).
- [ ] Click a line: the graph selects that pull request's head commit. Click one whose
      head the graph does not have (a branch not fetched): nothing breaks.

## 3. Mine and All; refreshes

- [ ] The heading shows `Mine ▾` and the count. If someone else opened a pull request,
      it is not listed; choose `All` in the chooser: it appears, and the count changes.
- [ ] Switch to another tab and back: the chooser still says `All`.
- [ ] On github.com, add a commit to `waiting-two` or close a pull request. Nothing
      changes in GitPerseus by itself within a minute (there is no timer of its own).
- [ ] Press Fetch in the toolbar: the list follows GitHub.
- [ ] Right-click the heading: a menu with `Refresh`. Choose it: the list is asked again.
- [ ] The `+` on the heading opens the Create pull request dialog.

## 4. The menu

- [ ] Right-click `Ready one`: `Check out`, `Open on GitHub`, `Merge…`, `Copy number`.
- [ ] `Copy number`, then paste in any text field: `#N`.
- [ ] `Open on GitHub`: the browser opens that pull request's page.
- [ ] `Check out`: the current branch becomes `ready-one`, tracking `origin/ready-one`.
      Double-clicking a line does the same.

## 5. Merging

- [ ] `Merge…` on `Draft three`: the dialog asks `Merge #N into main on GitHub?`, shows
      the title, and `Merge #N` is disabled with `This is a draft`.
- [ ] `Merge…` on `Ready one`: only the merge methods the repository allows are offered
      (change them in the repository's settings on github.com to check), the first is
      chosen, and the dialog says it cannot be undone. Escape closes it and nothing
      happens.
- [ ] Open it again; on github.com push a new commit to `ready-one` first; then press
      `Merge #N`: the notice says `#N changed on GitHub. Refresh and look again.` and
      nothing is merged.
- [ ] Choose `Refresh`, open `Merge…` again and press `Merge #N`: the notice says it was
      merged, with a `Fetch` button and no title in it. Press `Fetch`: the toolbar's
      fetch runs, and the pull request is gone from the list. Nothing local changed (your
      branches are as they were).

## 6. More on GitHub… and Into repository

- [ ] (Optional, needs more than 100 open pull requests on a repository you can read.)
      The last line is `More on GitHub…`; clicking it opens the repository's pull request
      page.
- [ ] Fork any small public repository on github.com, clone your fork into
      `~/Desktop/perseus-smoke-17/fork` with HTTPS, make a branch with one commit and push
      it. Open it in GitPerseus and let the section load. Open Create pull request…:
      `Into repository` shows the original repository (chosen) and your fork, and Into is
      the original's default branch. Choose your fork: Into offers the fork's branches.
      Close the dialog without creating anything.

## Afterwards

- Delete `YOU/perseus-smoke-17` on github.com (and the fork, if you made one).
- Delete `~/Desktop/perseus-smoke-17`.

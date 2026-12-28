# Milestone 17 smoke check: the GitHub sign-in answers HTTPS

This checks what only the real window and the real GitHub show of Part 2 of
`docs/superpowers/specs/2026-12-24-remotes-and-github-design.md`. While GitPerseus is
connected to GitHub, a clone, fetch, pull or push to an `https://github.com/…` address
asks you for nothing. The profile button sits at the right end of the toolbar. Four
notices say when the sign-in is not used, or did not work. The check takes about forty
minutes. Tick each box when you see what it describes. If something looks different, write
down what you saw next to the step.

GitPerseus cannot sign in for you. The steps use your own GitHub account and one private
repository of yours. Everything GitPerseus writes on your machine goes into
`/tmp/mg17-signin`, which the steps make and delete. Your global Git settings,
`~/.gitconfig` and `~/.ssh`, are not changed.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`. Start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- Git 2.46 or newer (`git --version`). With an older Git the sign-in is never used, and
  every run works as it did before.
- A GitHub account, and a **private** repository of yours that you can push to. Below it
  is `OWNER/REPO`: put your own names in its place. A private repository shows that no
  password was asked, because GitHub refuses a private repository to anyone it does not
  know.
- If your global Git settings rewrite `https://github.com/` to SSH
  (`git config --global --get-regexp '^url\.'` shows an `insteadOf` for it), the sign-in
  is not used, by design. Do this check on a machine without that rewrite.
- A throwaway folder. Copy these lines into Terminal as they are:

  ```sh
  rm -rf /tmp/mg17-signin && mkdir -p /tmp/mg17-signin
  ```

## 1. Connect, and the profile button

- [ ] Open any repository, for example one in `/tmp`. At the far right end of the
      toolbar there is a button with a person's head and shoulders. If you have not
      opened Settings since GitPerseus started, it reads `Sign in`. It may read `Sign in`
      even when you are connected, until GitPerseus has read your account.
- [ ] With VoiceOver on (Cmd+F5), move to it. It is read as the `GitHub account` group,
      then the button's own words. Turn VoiceOver off.
- [ ] If you are connected already: open Settings → GitHub → `Disconnect`, and close
      Settings. The button reads `Sign in`.
- [ ] Click `Sign in`. The `Connect to GitHub` dialog opens. Connect with your account
      (copy the code, `Open GitHub`, approve). The dialog closes by itself, and the
      button now shows your GitHub login.
- [ ] Click your login. Settings opens, scrolled to the GitHub section, with the focus on
      its first button. Under `Connected as LOGIN` it says
      `HTTPS to github.com uses this sign-in.` Close Settings.

## 2. Clone a private repository over HTTPS with no password asked

- [ ] Choose Clone. Address: `https://github.com/OWNER/REPO.git`. Folder:
      `/tmp/mg17-signin`. Clone it. No password or user name dialog appears, and no
      macOS dialog asks for a GitHub password. (macOS may ask once whether GitPerseus may
      use its own Keychain item: that is GitPerseus reading its own sign-in.) The clone opens
      in a tab, with its files checked out.
- [ ] Open the operation log in the bottom panel. The clone is two lines: a
      `git … clone --progress --no-checkout --no-recurse-submodules …` with
      `-c credential.helper=` among its settings, then `git reset --hard --quiet`. No line
      shows anything like a token (`gho_…`, `ghu_…` or a long random string).

## 3. Fetch, pull and push

Make a branch to push, in the clone only. Copy into Terminal (replace `REPO` with the
clone's folder name):

```sh
cd /tmp/mg17-signin/REPO
git config user.name "Smoke Test" && git config user.email "smoke@example.com"
git switch -c mg17-smoke && git commit --allow-empty -qm "GitPerseus smoke check"
```

- [ ] Click Fetch. Fetch fetches every remote, one run per remote; the clone has only
      `origin`. It finishes with no dialog. In the operation log the run reads
      `git … fetch --prune --progress --no-recurse-submodules -- origin`.
- [ ] Click Push. The branch has no upstream yet, so the `Push mg17-smoke` dialog opens.
      Accept `origin` and `mg17-smoke`. The push finishes with no password dialog. On
      github.com the repository now has the branch `mg17-smoke`, and in GitPerseus it is the
      branch's upstream.
- [ ] Click Pull. It fetches `origin`, then merges, with no dialog. (Nothing new arrives.)

## 4. A repository whose own settings change how it connects

This makes the clone's own `.git/config` point Git at a proxy, as a downloaded folder
could. The proxy is a port where nothing listens, so the fetch fails. That failure shows
that Git went to the proxy without the sign-in. Copy into Terminal:

```sh
git -C /tmp/mg17-signin/REPO config http.proxy http://127.0.0.1:9
```

- [ ] Click Fetch. A notice says
      `This repository's own Git settings change how it connects. GitPerseus will not use your GitHub sign-in here.`
      It has no button. The fetch then fails with Git's connection error. It may ask you
      for a password first: GitPerseus is not answering for you here. Cancel any such
      dialog.
- [ ] Click Fetch again. The notice does not come again in this run of GitPerseus.
- [ ] Undo the setting, then click Fetch. It works with no dialog and no notice.

  ```sh
  git -C /tmp/mg17-signin/REPO config --unset http.proxy
  ```

## 5. A repository with a pre-push hook

Git LFS and husky install a hook like this. Copy into Terminal:

```sh
cd /tmp/mg17-signin/REPO
printf '#!/bin/sh\nexit 0\n' > .git/hooks/pre-push && chmod +x .git/hooks/pre-push
git commit --allow-empty -qm "GitPerseus smoke check 2"
```

- [ ] Click Push. A notice says
      `This repository runs its own program when you push. GitPerseus will not use your GitHub sign-in for pushes here.`
      It has no button. The push then goes on the way it did before GitPerseus had the
      sign-in. Your own credential helper may answer it, or a password dialog may ask.
      Cancel the dialog if one appears.
- [ ] Click Fetch. It works with no dialog: only pushes are affected.
- [ ] Remove the hook (`rm /tmp/mg17-signin/REPO/.git/hooks/pre-push`), then click Push.
      It works with no dialog and no notice.

## 6. Not connected

- [ ] Open Settings → GitHub → `Disconnect`. Close Settings. The profile button reads
      `Sign in`.
- [ ] Click Fetch in the clone. A notice says
      `Connect to GitHub to use HTTPS without a password.` with a `Connect…` button. The
      fetch goes on the way it did before GitPerseus had the sign-in. Your own credential
      helper may answer it, or a password dialog may ask. Cancel the dialog if one
      appears.
- [ ] Click Fetch again. The notice does not come again in this run of GitPerseus.
- [ ] Click `Connect…` on the notice (in the bell's list if its card has gone). The
      `Connect to GitHub` dialog opens. Connect. The dialog closes, the notice's
      `Connect…` button goes, and the profile button shows your login.
- [ ] Click Fetch. It works with no dialog.

## 7. When the sign-in does not work

- [ ] On github.com, open Settings → Applications → Authorized OAuth Apps, and revoke
      GitPerseus. Back in GitPerseus, click Fetch in the clone. One failure notice says
      `GitPerseus could not sign in to GitHub for this run. Connect again, or ask the organisation to allow GitPerseus.`
      with a `Connect…` button. No other failure notice comes for the same fetch, and no
      password dialog appears. (If GitPerseus asked GitHub for pull requests in between, it
      may have learned of the revoke there first and dropped the sign-in. Then the notice
      is section 6's `Connect to GitHub to use HTTPS without a password.` That is also
      right.)
- [ ] Click `Connect…`, connect again, then click Fetch. It works with no dialog.

## 8. Publish and pull requests over HTTPS

GitPerseus uses an HTTPS address for a repository it publishes only when it holds no SSH key
of its own (Settings → GitHub shows no key). If it holds one, the address is SSH and the
sign-in is not used: skip the publish steps, or remove the key there first.

Make a small repository to publish. Copy into Terminal:

```sh
git init -q -b main /tmp/mg17-signin/publish && cd /tmp/mg17-signin/publish
git config user.name "Smoke Test" && git config user.email "smoke@example.com"
git commit --allow-empty -qm "GitPerseus smoke check: publish"
```

- [ ] Open `/tmp/mg17-signin/publish` in GitPerseus. Right-click the REMOTE heading in the
      sidebar and choose `Publish to GitHub…`. Name it `mg17-publish`, keep `Private`
      ticked, and click `Publish`. No password or user name dialog appears. The dialog
      closes, and on github.com your account now has the private repository
      `mg17-publish` with the branch `main`.
- [ ] In the operation log, the push line reads
      `git … push … -- origin refs/heads/main:refs/heads/main` with `-c credential.helper=`
      among its settings. No line shows anything like a token.

For the pull request: on github.com, open a pull request in `OWNER/REPO` from the branch
`mg17-smoke` (section 3) into its default branch. Note its number, `N`. Then make the
clone forget that branch, so checking the pull request out has to fetch. Copy into
Terminal (replace `REPO` with the clone's folder name):

```sh
cd /tmp/mg17-signin/REPO
git switch -q "$(git rev-parse --abbrev-ref origin/HEAD | cut -d/ -f2-)"
git branch -q -D mg17-smoke && git branch -q -r -d origin/mg17-smoke
```

- [ ] In the clone's tab, open the `PULL REQUESTS` section in the sidebar. It lists the
      pull request `#N` (click `Refresh` on the section's menu if it does not yet).
- [ ] Right-click it and choose `Check out`. No password or user name dialog appears.
      The branch `mg17-smoke` is checked out again.
- [ ] In the operation log, the fetch line reads
      `git … fetch --prune --progress --no-recurse-submodules -- origin`, with
      `-c credential.helper=` among its settings. No line shows anything like a token.
      (A pull request from a fork fetches `refs/pull/N/head` into `pr/N` the same way;
      this check uses your own branch because a fork needs a second account.)

## 9. Clean up

- [ ] On github.com, close the pull request `#N`, delete the branch `mg17-smoke` from your
      repository, and delete the repository `mg17-publish` (its Settings → Delete).
- [ ] Close the clone's and the publish repository's tabs in GitPerseus, then run
      `rm -rf /tmp/mg17-signin`.

## Known limits (not faults)

These are accepted in the design. Do not report them:

- A clone that used the sign-in checks its files out in a second run. So a
  `post-checkout` hook from Git's template folder does not run for it.
- A fetch that uses the sign-in does no automatic maintenance (`git gc --auto`). The next
  plain Git command does it.
- A fetch that uses the sign-in runs no hooks and does not fetch submodules. A push that
  uses it does not push submodules on demand.
- A push in a repository with a `pre-push` or `reference-transaction` hook does not use
  the sign-in (section 5).
- A fetch of a public repository sends the sign-in to GitHub too. After the sign-in is
  revoked, such a fetch fails with the section 7 notice until you connect again or
  disconnect.
- Each notice comes at most once per repository per run of GitPerseus. All clones share one
  notice.
- An address written `https://GitHub.com/…`, or with a user name or a port in it, does not
  use the sign-in.
- An organisation that restricts apps must approve GitPerseus before the sign-in works for
  its repositories.
- The profile button reads `Sign in` after GitPerseus starts, until something reads your
  account: opening Settings, or pressing the button. GitPerseus does not read the Keychain
  at launch.

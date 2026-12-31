# Milestone 5 smoke check: remotes

This takes about an hour. Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

You need:

- A Mac set to switch between Light and Dark in **System Settings → Appearance**.
- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder. At startup no notice may say that Git cannot ask
  for a password in this run; if one does, the bundle lacks `perseus-askpass`:
  rebuild before going on.
- Two real remotes that you choose and control. Write their addresses here before you
  start. Never write a password, a token or an account name into this file.
  - HTTPS remote: `<HTTPS-REMOTE-ADDRESS — e.g. https://host/owner/repo.git — fill in>`
  - SSH remote: `<SSH-REMOTE-ADDRESS — e.g. git@host:owner/repo.git — fill in>`
  - Each remote must have a branch `main` with at least one commit. You must be able to
    push to both remotes, and to install a server-side hook or branch protection on one
    of them, if your host allows it (step 7).
- For the HTTPS remote: no credential helper may answer for it. Check with
  `git config --show-origin --get-all credential.helper`. If a helper is listed,
  run the steps in a user account without one, or remove the host's entry from that
  helper first, so that Git has to ask.
- For the SSH remote: a key protected by a passphrase. The key must not be loaded in
  `ssh-agent` (run `ssh-add -D` first) and must not be in the Keychain.
- A large repository, for the cancel steps. Any public repository with a few hundred
  megabytes of history will do, for example a big open-source project.
- A folder for the clones: `mkdir -p ~/Desktop/perseus-smoke-5`. Delete it at the end.

Before you start, note the time. In the last step, it tells you which processes are
from this session.

## 1. Clone over HTTPS: a wrong password, then the right one

1. [ ] Start GitPerseus. Click **Clone…** in the tab bar. Paste the HTTPS address with
   two spaces before it and a line break after it. Click **Choose folder…** and pick
   `~/Desktop/perseus-smoke-5`. The dialog says the clone goes into a new folder inside
   that folder, named after the repository.
2. [ ] Click **Clone**. The dialog closes. The left end of the status bar says
   "Cloning into …/perseus-smoke-5", with a Cancel button.
3. [ ] A dialog asks for a user name. Its title names the operation and the address,
   for example "Clone of https://host/owner/repo.git into a new folder “repo”". Below
   the title is Git's own question. The answer field shows what you type.
4. [ ] Type your user name and press Enter. A second dialog asks for the password.
   It names the same clone. The field shows dots, and there is no button to show the
   password.
5. [ ] Type a wrong password and press Enter. The clone fails with an error notice
   that shows Git's own text (for example "Authentication failed for …"). No new
   tab opens. The folder `~/Desktop/perseus-smoke-5/<repo>` does not exist.
6. [ ] The notice has an **Edit and try again…** button. Press it: the notice goes
   and the clone dialog opens again with the same address and folder filled in.
   Clone again with the right password. The status bar's left end shows Git's phases
   ("Receiving objects 37%" and so on), then they go away. A new tab opens for the
   repository and is selected.

## 2. Clone with a password inside the address

Use a password or token that you can revoke afterwards.

1. [ ] Delete the clone from step 1:
   `rm -rf ~/Desktop/perseus-smoke-5/<repo>`.
2. [ ] Click **Clone…** and paste the HTTPS address in this form:
   `https://<user>:<password>@host/owner/repo.git`. While you type, the dialog shows a
   hint: the password will not be used or saved, and the user name is kept in the new
   repository's settings. The hint does not repeat the user name.
3. [ ] Pick the folder and click **Clone**. An information notice says, once: "The address
   held a password. It was not used and is not saved: Git asks for it instead."
4. [ ] A password dialog appears and names this clone. Type the password and press
   Enter. The clone finishes and opens in a tab.
5. [ ] Check that the password is in no configuration file and no log. Replace
   `<password>` with the password you pasted. All three commands must print nothing:

   ```sh
   grep -rF -- '<password>' ~/Desktop/perseus-smoke-5/<repo>/.git/config ~/Desktop/perseus-smoke-5/<repo>/.git/logs
   grep -rF -- '<password>' ~/Library/Application\ Support/com.gitperseus.app
   grep -rF -- '<password>' ~/.gitconfig ~/.config/git 2>/dev/null
   ```

6. [ ] `git -C ~/Desktop/perseus-smoke-5/<repo> remote get-url origin` prints the
   address with the user name and without the password.
7. [ ] Clone the same address with the password inside it once more, into a
   folder where it fails (for example, pick the folder holding the clone you just
   made, so the new folder already exists and is not empty). The failure notice
   has **Edit and try again…**; press it. The reopened dialog's address keeps the
   user name and holds no password: `https://<user>@host/owner/repo.git`.
8. [ ] An address with a query: click **Clone…** and paste the HTTPS address with
   `?x=1` at its end. Choose the folder and click **Clone**. A notice says the
   address cannot be cloned; nothing is created. Press **Edit and try again…**,
   remove `?x=1` and press **Escape** (no need to clone again).
9. [ ] Revoke the password or token.

## 3. SSH: a passphrase, and a first connection to an unknown host

1. [ ] Back up your known-hosts file:
   `cp ~/.ssh/known_hosts ~/.ssh/known_hosts.bak`. Remove the SSH remote's host
   from it: `ssh-keygen -R <ssh-host>`.
2. [ ] Click **Clone…** and paste the SSH address. Pick the folder and click
   **Clone**.
3. [ ] A dialog shows SSH's question about the unknown host in full: the host, the
   key fingerprint and "Are you sure you want to continue connecting
   (yes/no/[fingerprint])?". The line breaks are kept. There are no Yes or No
   buttons. You answer by typing in a field that shows what you type.
4. [ ] Type `no` and press Enter. The clone fails cleanly with a notice. No tab
   opens and no folder is left.
5. [ ] Clone again and answer `yes`. A dialog then asks for the key's passphrase. It
   names the clone, and its field shows dots. Type the passphrase. The clone finishes
   and opens in a tab.
6. [ ] Restore your known-hosts file if you want the original back:
   `mv ~/.ssh/known_hosts.bak ~/.ssh/known_hosts`.

## 4. Fetch, pull and push in an open tab

1. [ ] In the HTTPS clone's tab, click **Fetch**. Git asks for the password, and the
   dialog says "Fetch in the repository “<repo>”". While the fetch runs, Fetch, Pull,
   Push, Branch and Stash are greyed out, and the left end of the status bar says
   "Fetching <repo>". Its Cancel button still works, above the password dialog.
2. [ ] Click **Pull**. If you have no new commits, it finishes quietly.
3. [ ] Make a commit in the tab (edit a file, stage it, commit it). Click **Push**.
   The dialog names "Push in the repository “<repo>”". After you answer, the remote
   has the commit.

## 5. Closing the prompt dialog

1. [ ] Click **Fetch** in the HTTPS tab. When the password dialog appears, press
   Escape. The dialog closes and the fetch fails with a notice that says the
   credential prompt was cancelled. Nothing else is asked.
2. [ ] Do it again, and this time click **Refuse**. You see the same result. The
   dialog's text said that refusing makes the fetch fail to sign in.

## 6. Cancel during a large fetch or clone

1. [ ] Clone the large repository into the smoke folder. While "Receiving objects"
   counts up, click **Cancel** at the left end of the status bar. Within a few seconds, it says
   "…: cancelled. Nothing was kept." and then goes away. No error notice appears and
   no tab opens.
2. [ ] `ls ~/Desktop/perseus-smoke-5` shows no folder for the large repository. The
   core removes the folder it created, and leaves an empty folder you chose yourself
   empty.
3. [ ] Clone the large repository again and let it finish. Make it look out of date
   (`git -C <it> reset --hard HEAD~50`, then
   `git -C <it> update-ref -d refs/remotes/origin/<default-branch>`). In its tab,
   click **Fetch** and then **Cancel**. The fetch stops within a few seconds, and the
   toolbar is usable again.

## 7. Push rejected, then forced with a lease

1. [ ] In Terminal, clone the HTTPS remote a second time somewhere else. Commit
   there, and push. The remote is now ahead of your GitPerseus tab.
2. [ ] In the GitPerseus tab, make a different commit and click **Push**. A notice says
   "Pushing main in <repo> was refused." with the remote's reason, and has a
   **Force push…** button. A confirmation also opens by itself; click **Cancel**.
   Switch to another tab and back: the notice is still there.
3. [ ] Press **Force push…**. A confirmation opens, titled "Force push main to
   origin/main?". Its text quotes the rejection and names
   `git push --force-with-lease`. It says what the push overwrites on the remote
   and which commit the lease is on (the short id of `origin/main`). Click
   **Cancel**. Nothing is pushed, and the notice with its button stays.
4. [ ] Push one more commit from the Terminal clone. Press **Force push…** on the
   notice again. While the confirmation is open, fetch from Terminal:
   `git -C <tab's folder> fetch`. The confirmation closes by itself, because
   `origin/main` moved.
5. [ ] Press **Force push…** again, look at `origin/main` in the graph (the
   confirmation now names its new short id), and confirm with **Force push**. A last
   confirmation asks "Replace origin/main for good?"; confirm with **Yes, force push**. The
   notice goes, and the remote's `main` is now your commit.
6. [ ] Push from the Terminal clone again (with `--force`) so the remote moves.
   Without fetching, push from GitPerseus: the confirmation opens by itself. Confirm it
   and the last question. The push fails with "is no longer at …, the commit you
   confirmed". No second force is offered for that failure.
7. [ ] If you can install a server-side hook or branch protection that refuses
   pushes, do it. Push from GitPerseus. The failure is shown as a notice, and no force is
   offered.

## 8. A pull that conflicts

1. [ ] Make the remote and the tab change the same line of the same file, in
   commits on each side. Click **Pull** in the tab.
2. [ ] The pull ends without an error notice. The banner "The merge stopped." (or
   "The rebase stopped.", depending on your `pull.rebase`) appears above the panes.
   It lists the conflicted file. Abort it from the banner.

## 9. A prompt arriving while a confirmation is open

1. [ ] In the HTTPS tab, change a file so that it appears in Working changes. Click
   **Fetch**, and before Git asks, click **Discard** on that file. The discard
   confirmation opens. Then the password dialog appears above it, and its field has
   the focus.
2. [ ] Type the password and press Enter. Only the password dialog is answered. The
   confirmation is still open, and it now has the focus on **Cancel**.
3. [ ] Do it the other way round: start a fetch, and while the password dialog is
   open, trigger a confirmation from the references panel with the mouse. The
   confirmation does not take the focus. What you type keeps going into the password
   field.
4. [ ] The running item out of the way of dialogs: make the window as small as it
   goes (drag its corner), start a fetch, and while it waits for the password look
   at the left end of the status bar. While the password dialog (or any dialog) is
   open, it stays there, not dimmed, and no part of any dialog lies over the status
   bar or touches it. Its **Cancel** works with the mouse and the password field
   keeps the focus. Nothing is drawn along the top edge of the window.

## 10. Closing the tab during a fetch

1. [ ] Click **Fetch** in the large repository's tab, and close the tab while it runs.
   A confirmation asks first: "Close <repo>?", saying that the fetch is cancelled.
   Click **Close tab**. The status bar's left end shows the fetch as cancelled and
   then it goes away. No error notice appears, and no password dialog appears afterwards.

## 11. Light and dark

1. [ ] Switch Appearance to Dark, then to Light. The clone dialog, the password
   dialog, the status bar's running item and the force-push confirmation follow, and stay
   readable in both.

## 12. Nothing left running

1. [ ] Quit GitPerseus (⌘Q).
2. [ ] Run this command. No line may show a process started after the time you noted
   at the start:

   ```sh
   ps -axo pid,ppid,pgid,lstart,command | grep -E "[g]it |[s]sh |[p]erseus-askpass|[_]perseus_env_"
   ```

3. [ ] Delete the smoke folder: `rm -rf ~/Desktop/perseus-smoke-5`.

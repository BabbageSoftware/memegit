# Milestone 6 smoke check: the whole of phase 1

This walks through every phase 1 feature (design §7.6) once, then the parts of the
last milestone that only the real window shows: search, the operation log, themes and
settings. It takes about two hours. Tick each box when you see what it describes. If
something looks different, write down what you saw next to the step.

You need:

- A Mac set to switch between Light and Dark in **System Settings → Appearance**.
- memegit built (`npm run tauri build`), in the project's `target/release` folder.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- One remote that you choose and control, with a branch `main` you may push to and
  force push to. Write its address here before you start. Never write a password, a
  token or an account name into this file.
  - Remote: `<REMOTE-ADDRESS — e.g. https://host/owner/repo.git or git@host:owner/repo.git — fill in>`
- A large local repository for the search and scroll steps: `target/fixtures/history`
  from the project (or any repository with tens of thousands of commits). Do not commit
  in it.
- A folder for this session: `mkdir -p ~/Desktop/memegit-smoke-6`. Delete it at the end.

Before you start, note the time. In the last step, it tells you which processes are
from this session.

## 1. Repositories

1. [ ] Start memegit with no saved tabs. The window shows the name, the version and,
   if you used memegit before, the recent repositories.
2. [ ] Click **New…** and create `~/Desktop/memegit-smoke-6/local`. A tab opens for it.
   The header says "main (no commits yet)"; the graph is empty.
3. [ ] Click **Clone…**, enter the remote's address, choose `~/Desktop/memegit-smoke-6`
   and clone. Progress shows at the bottom right; a second tab opens.
4. [ ] Click **Open…** and open the large repository. A third tab opens and its first
   rows appear within a second.
5. [ ] Quit memegit (⌘Q) and start it again. The three tabs come back, in the same
   order, with the same tab selected.

## 2. History

1. [ ] In the cloned repository, the graph shows branch and tag labels on their commits.
2. [ ] Click a commit. The right side shows its message, author and changed files.
3. [ ] Click a changed file. Its diff opens in the bottom panel, with **Diff** pressed in
   the panel's strip.

## 3. Working changes

1. [ ] In the `local` tab, create two files in its folder with Finder or a text editor.
   They appear under Unstaged within a moment.
2. [ ] Stage one file with its button; stage one hunk of the other from its diff; then
   select one line of a remaining hunk and stage just that line. Each shows under Staged.
3. [ ] Unstage the line again. It goes back to Unstaged.
4. [ ] Write a message and click **Commit**. The graph shows the new commit.
5. [ ] Turn on **Amend**: the message box fills with the last message. Change it and
   commit. The graph shows one commit with the new message.
6. [ ] Change a file, then discard it. A confirmation says it cannot be undone; confirm.
   The change is gone.

## 4. Branches

1. [ ] Create a branch `feature` from the references menu and switch to it. The header
   says `feature`.
2. [ ] Rename it to `feature-2`. The references list shows the new name.
3. [ ] Commit on `feature-2`, switch to `main`, and delete `feature-2`. A confirmation
   says the branch is not fully merged; cancel it.
4. [ ] Merge `feature-2` into `main`. Then make a branch from an older commit, commit on
   it, and rebase it onto `main`. The graph shows it on top of `main`.
5. [ ] Cherry-pick a commit of another branch onto the current one, then revert it.
   Two new commits appear.
6. [ ] Reset to the previous commit with Soft, then Mixed: the changes stay in the
   working tree. Reset with Hard: a confirmation appears first; confirm, and the
   changes are gone.

## 5. Stash

1. [ ] Change a file and save a stash with the message `<any message>`. The stash list
   shows it with the message.
2. [ ] Apply it: the change comes back and the stash stays. Pop it: the stash is gone.
3. [ ] Save another stash and drop it. A confirmation appears first; confirm.

## 6. Remotes

1. [ ] In the cloned tab, click **Fetch**, then **Pull**. Progress shows Git's phases.
   The pull follows your Git configuration (merge, rebase or fast-forward only).
2. [ ] Create a new branch, commit, and click **Push**. The branch is pushed and gets
   an upstream; the references list shows its remote branch.
3. [ ] Amend that commit and use **Force push**. A confirmation names the remote branch
   and the commit you last fetched; confirm. The operation log (step 10) shows
   `--force-with-lease`.

## 7. Conflicts

1. [ ] In `local`, make two branches change the same line differently and merge one
   into the other. A banner offers Continue and Abort, and the file is listed as
   conflicted.
2. [ ] Take one side whole for the file. Then start the merge again, edit the file by
   hand in the editor with the conflict markers visible, save, and mark it resolved.
3. [ ] Click **Continue**. The merge commit appears. Start a cherry-pick that conflicts
   and use **Skip**, then another and use **Abort**: the banner goes away each time.

## 8. Terminal

1. [ ] The terminal checks from `docs/smoke/milestone-6-terminal.md` are folded into
   this section when the terminal joins this branch. Until then, run that file.

## 9. Search

1. [ ] In the large repository, type a word that appears in commit messages into the
   search box above the graph. Typing stays smooth; about a sixth of a second after you
   stop, the box says how many commits match ("17 matches"; "No matches" for none).
2. [ ] Press Enter. The first match is selected and scrolled into view, with no blank
   rows on the way; the box says "1 of 17". Enter again goes to the next match;
   Shift+Enter to the previous. From the last match, Enter goes to the first.
3. [ ] Search for an author's name, then for the first 7 characters of a commit id.
   Both find the commits.
4. [ ] Press Escape. The search box empties and the graph has the focus: the arrow keys
   move its selection.
5. [ ] Search for a word, then create a branch from the references menu. The count is
   cleared and the search runs again on the new graph.

## 10. The operation log and its notices

1. [ ] Click **Operation log** in the bottom panel's strip. The log lists the Git
   commands of this session, newest first, each with its time and exit status. Click
   one: its output opens below it, in a region that scrolls.
2. [ ] Run a command that fails (for example, push with the network off, or delete a
   branch that is checked out in another worktree). An error notice appears with a
   **Show in operation log** link. Click it. The bottom panel opens on the operation
   log, with that command's entry marked, opened and scrolled into view.
3. [ ] Click the collapse button at the right of the strip: the panel shrinks to its
   strip. Click it again: it opens on the same member.
4. [ ] Close every tab. The bottom panel's strip shows **Operation log** only; it stays
   closed until you choose it.

## 11. The login shell's environment

1. [ ] Quit memegit. Add `sleep 10` as the first line of your login shell's profile
   file (`<your login shell's profile file, e.g. ~/.zprofile — fill in>`). Start
   memegit and wait ten seconds.
2. [ ] A notice says, in plain words, that memegit could not read your login shell's
   environment and that hooks, credential helpers and signing programs may not find
   their tools, with the reason below ("… did not answer within 5000 ms."). It shows
   no environment variable's value.
3. [ ] Fetch twice. The notice does not appear again. Dismiss it; it stays gone until
   memegit is restarted.
4. [ ] Quit memegit and remove the `sleep 10` line again.

## 12. Themes and settings

These are only visible in the real window.

1. [ ] Set the Mac to Dark. Click the settings button (⚙) at the right of the tab bar.
   A dialog shows Light, Dark and System, with System chosen. Press Tab: focus moves
   between the chosen theme and **Close** and never leaves the dialog. Press Escape:
   the dialog closes and the settings button has the focus again.
2. [ ] With System chosen, switch the Mac between Light and Dark. memegit follows at
   once, without a restart: the graph, the open diff editor, the conflict editor,
   dialogs, notices and (after the terminal joins) the terminal all switch.
3. [ ] Choose Light while the Mac is Dark. Everything switches to light and stays light
   when the Mac changes. Choose Dark while the Mac is Light: everything is dark.
4. [ ] With Dark chosen and the Mac set to Light, quit memegit and start it again.
   Watch the window as it opens: it never shows a light frame before the dark one. Do
   the same with Light chosen and the Mac set to Dark.
5. [ ] Make Git ask for a password: fetch from a remote whose credentials are not
   stored (see the milestone 5 smoke file for how). Right after clicking **Fetch**,
   open the settings dialog. When the password dialog appears above it, typing goes
   into the password field, and Escape refuses the password only: the settings dialog
   stays open and does not react. When the password dialog has closed, the chosen
   theme in the settings dialog has the focus again.
6. [ ] Quit memegit. In `~/Library/Application Support/com.memegit.app/settings.json`,
   change the theme to `"Sepia"` and start memegit. It opens with System chosen, and
   the tabs and the recent list are still there.

## 13. Nothing left running

1. [ ] Quit memegit (⌘Q).
2. [ ] Run this command. No line may show a process started after the time you noted
   at the start:

   ```sh
   ps -axo pid,ppid,pgid,lstart,command | grep -E "[g]it |[s]sh |[m]emegit-askpass|[_]memegit_env_|[m]emegit"
   ```

3. [ ] Run this command. No shell may be listed whose parent is gone and that started
   after the time you noted (a login shell memegit asked for its environment, or a
   terminal's shell):

   ```sh
   ps -axo pid,ppid,lstart,command | grep -E "[z]sh|[b]ash|[f]ish"
   ```

4. [ ] Delete the smoke folder: `rm -rf ~/Desktop/memegit-smoke-6`.

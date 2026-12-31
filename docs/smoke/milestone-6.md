# Milestone 6 smoke check: the whole of phase 1

This walks through every phase 1 feature (design §7.6) once, then the parts of the
last milestone that only the real window shows: the terminal, search, the operation
log, themes and settings. It takes about two and a quarter hours. Tick each box when you see what it describes. If
something looks different, write down what you saw next to the step.

You need:

- A Mac set to switch between Light and Dark in **System Settings → Appearance**.
- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- One remote that you choose and control, with a branch `main` you may push to and
  force push to. Write its address here before you start. Never write a password, a
  token or an account name into this file.
  - Remote: `<REMOTE-ADDRESS — e.g. https://host/owner/repo.git or git@host:owner/repo.git — fill in>`
- A large local repository for the search and scroll steps: `target/fixtures/history`
  from the project (or any repository with tens of thousands of commits). Do not commit
  in it.
- A folder for this session: `mkdir -p ~/Desktop/perseus-smoke-6`. Delete it at the end.
- The Terminal app (or another terminal outside GitPerseus) for the `ps` checks.

Before you start, note the time. In the last step, it tells you which processes are
from this session.

## Processes

How GitPerseus's processes look in `ps`: the shell GitPerseus starts is your login
shell's path followed by `-l`, for example `/bin/zsh -l` or
`/opt/homebrew/bin/fish -l`, and its parent id is GitPerseus's (`pgrep -x perseus`
prints it). The shells of your own Terminal-app windows look different (`-zsh`,
with `login` as parent), so never count those. The terminal steps (section 8) find GitPerseus's
processes by the ids its shell prints, which works whatever your shell is.
After GitPerseus has quit, anything it left behind has parent id 1; this command
lists such leftovers (a shell ending in `sh` run with `-l`, `yes`,
`sleep 1000`, or a `_perseus_env_` probe):

    ps -axo pid,ppid,command | awk '$2 == 1 && (($3 ~ /sh$/ && $4 == "-l" && NF == 4) || / yes$/ || /sleep 1000/ || /_perseus_env_/)'

On a machine with no leftovers it prints nothing.
An editor's built-in terminal also looks like `<shell> -l`, but its parent is
the editor, so this command does not list it; `ssh-agent -l` is not matched
either. A `_perseus_env_` line is the short-lived shell GitPerseus starts to read
your login environment; ones left by earlier runs of GitPerseus (for example a run
that was force-quit) may already be there. You may remove old ones with
`pkill -f '_perseus_env_'` (your choice; it is not needed for this check).

0. [ ] Baseline, before section 1 and with GitPerseus not running: run the
   leftovers command once and note the lines it prints (often none). Each later
   run of it passes when it shows no line that was not in this baseline.

## 1. Repositories

1. [ ] Start GitPerseus with no saved tabs. The window shows the name, the version and,
   if you used GitPerseus before, the recent repositories.
2. [ ] Click **New…** and create `~/Desktop/perseus-smoke-6/local`. A tab opens for it.
   The toolbar's branch line says "main (no commits yet)"; the graph is empty.
3. [ ] Click **Clone…**, enter the remote's address, choose `~/Desktop/perseus-smoke-6`
   and clone. Progress shows at the left end of the status bar; a second tab opens.
4. [ ] Click **Open…** and open the large repository. A third tab opens and its first
   rows appear within a second.
5. [ ] Quit GitPerseus (⌘Q) and start it again. The three tabs come back, in the same
   order, with the same tab selected.
6. [ ] Keyboard on the tabs: click the selected tab, then press Right and Left. The
   next or previous tab is selected and shown; Home and End go to the first and the
   last. Tab from the tab bar moves on to **Open…** (the other tabs are reached with
   the arrows, not with Tab).
7. [ ] In the large repository's tab, scroll the graph down and select a commit, then
   switch to another tab and back. The graph is where you left it, with the same
   commit selected.
8. [ ] A gone tab stays until you close it: quit GitPerseus. In Finder, move
   `~/Desktop/perseus-smoke-6/local` to the Desktop. Start GitPerseus. The `local` tab is
   still there; selected, it says the repository is no longer available, that its
   folder was moved or deleted, and to close the tab. Switch tabs and back: it still
   says so. Quit and start again: it is still there. Move the folder back, then close
   the tab with its **×** and open the folder again with **Open…**.

## 2. History

1. [ ] In the cloned repository, the graph shows branch and tag labels on their commits.
2. [ ] Click a commit. The right side shows its message, author and changed files.
3. [ ] Click a changed file. Its diff opens in the centre, over the graph; the bottom
   panel's strip does not change.

## 3. Working changes

1. [ ] In the `local` tab, create two files in its folder with Finder or a text editor.
   They appear under Unstaged within a moment.
2. [ ] Stage one file with its button; stage one hunk of the other with the **Stage
   hunk** button on that hunk's header in its diff; then select one line of a remaining
   hunk and press **Stage selected lines**. Each shows under Staged.
3. [ ] Unstage the line again. It goes back to Unstaged.
4. [ ] Unstage the staged file with its button: it goes back to Unstaged. Stage it
   again. Open the staged hunk's diff and press **Unstage hunk** on its header: it goes
   back to Unstaged.
   Stage both again.
5. [ ] Write a message and click **Commit**. The graph shows the new commit.
6. [ ] Turn on **Amend**: the Summary and Description fields fill with the last message. Change it and
   commit. The graph shows one commit with the new message.
7. [ ] Change a file, then discard it. A confirmation says it cannot be undone; confirm.
   The change is gone.

## 4. Branches

1. [ ] Create a branch `feature` from the references menu and switch to it. The header
   says `feature`.
2. [ ] Rename it to `feature-2`. The references list shows the new name.
3. [ ] Commit on `feature-2`, switch to `main`, and delete `feature-2`. A confirmation
   says the branch is not fully merged; cancel it.
4. [ ] Merge `feature-2` into `main`. Then delete `feature-2`: it is merged now, so it
   is deleted without that warning, and the references list and the graph's labels
   no longer show it. Make a branch from an older commit, commit on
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
4. [ ] Change a file and save a stash leaving the message empty. It is saved; the stash
   list shows it with Git's own description (`WIP on <branch>: …`). Pop it.

## 6. Remotes

1. [ ] In the cloned tab, click **Fetch**, then **Pull**. Progress shows Git's phases.
   The pull follows your Git configuration (merge, rebase or fast-forward only).
2. [ ] Create a new branch, commit, and click **Push**. The `Push NAME` dialog asks where,
   with the branch's own name filled in; press **Push**. The branch is pushed and gets
   an upstream; the references list shows its remote branch.
3. [ ] Amend that commit and click **Push**. The remote refuses it: a notice says the
   push was refused and has a **Force push…** button, and a confirmation opens by itself.
   It names the remote branch and the commit you last fetched; confirm, then confirm the
   last question (`Yes, force push`). The notice goes, and the operation log (section 10)
   shows `--force-with-lease`.

## 7. Conflicts

1. [ ] In `local`, make two branches change the same line differently and merge one
   into the other. A banner offers Continue and Abort, and the file is listed as
   conflicted.
2. [ ] Take one side whole for the file. Then start the merge again, edit the file by
   hand in the editor with the conflict markers visible, save, and mark it resolved.
3. [ ] Click **Continue**. The merge commit appears. Start a cherry-pick that conflicts
   and use **Skip**, then another and use **Abort**: the banner goes away each time.

## 8. Terminal

1. [ ] In the bottom panel's strip, click **Terminal**. The panel shows a
   terminal in place of the diff, and within a second your shell's prompt
   appears in it, with the cursor blinking in the panel.
2. [ ] Type `pwd` and press Return. It prints the repository's folder.
3. [ ] Type `which git` (and one tool you installed yourself, for example
   `which brew` or `which node`) and press Return. Each prints a path: the
   tools of your login shell are found.
4. [ ] Type `git log --oneline --graph --color -5` and press Return. The
   output is coloured, in colours that match GitPerseus's theme.
5. [ ] Type `stty size` and press Return; note the two numbers. Make the
   window clearly wider and taller, run `stty size` again: both numbers grew.
6. [ ] Type `yes` and press Return. Lines of `y` scroll fast. While they do,
   click another commit in the graph: the app answers. After about five
   seconds press Ctrl-C: the scrolling stops and a prompt comes back. In
   Activity Monitor, GitPerseus's memory did not keep climbing while `yes` ran.
7. [ ] Type `less README.md` (or `vim` with any file) and press Return. It
   fills the panel; arrows and Escape work inside it and do nothing else in
   the app. Press `q` (in vim: `:q` and Return). The prompt comes back with
   the earlier output intact.
8. [ ] Copy three lines of text from another app (for example three
   commands, each `echo one`, `echo two`, `echo three`). Click in the
   terminal and press ⌘V. The three lines are pasted as typed text (with
   bracketed paste, your shell shows them before running them).
9. [ ] Select some text in the terminal with the mouse and press ⌘C; paste
   it into another app: it is the text you selected.
10. [ ] Press ⌘Esc. Focus leaves the terminal (pressing Tab now moves
   through the app's controls).
11. [ ] Click **Terminal** (pressed) to collapse the panel, then again to show
   it. Click **Operation log**, then **Terminal**. Each time the
   same session is there, with its earlier output.
12. [ ] Type `exit` and press Return. The panel says **The shell has
   exited.** and offers **Start a new session**; nothing restarts by itself.
   Click **Start a new session**: a new prompt appears.
13. [ ] In GitPerseus's terminal type `sleep 1000 & echo shell=$$ job=$!`
   and press Return (in fish: `sleep 1000 & echo shell=$fish_pid job=$last_pid`).
   Note the two numbers, here called SHELL and JOB. In the Terminal app run
   `ps -o pid,ppid,command -p SHELL,JOB` (with the numbers). It shows two
   lines: your shell with `-l` (its parent is GitPerseus's id) and `sleep 1000`
   (its parent is SHELL). Close the repository's tab in GitPerseus: a confirmation
   asks first, saying the terminal's shell and any program in it are ended; click
   **Close tab**. Within a few seconds run the same `ps -o …` command again. A clean run prints only the
   header line `  PID  PPID COMMAND`.
14. [ ] Open the repository again, show the terminal, run
   `sleep 1000 & echo shell=$$ job=$!` again and note the new numbers. Quit
   GitPerseus with ⌘Q. Run `ps -o pid,ppid,command -p SHELL,JOB` with them: only
   the header line. Run the leftovers command from the top of this file (Processes):
   it prints no line beyond the baseline of step 0.
15. [ ] Open the repository again and show the terminal. Type
   `echo hello` and press Return: the small output appears at once, in full.
16. [ ] Type `seq 1 200000` and press Return. The numbers scroll and the
   prompt comes back; scroll up a little: the last lines end at `200000`
   with no line missing or out of order just before it.
17. [ ] Start a long build or other long output, for example
   `for i in $(seq 1 30); do seq 1 20000; sleep 1; done`. While it runs,
   minimise GitPerseus (⌘M) or cover it fully with another window for about
   ten seconds, then bring it back. The output may have come more slowly
   meanwhile, but nothing is stuck: it carries on, and when the prompt
   returns the last line is `20000`.
18. [ ] Run `seq 1 300000; exit` (a large output, then the shell exits).
   All of it is shown, ending at `300000`, and only then does the panel say
   **The shell has exited.** Typing in the panel now shows no error message.
   Click **Start a new session**.
19. [ ] Type `echo shell=$$` (fish: `echo shell=$fish_pid`), press Return
   and note the number SHELL. Type `yes` and press Return. While the lines
   scroll, in the Terminal app run `pgrep -P SHELL`: it prints the id of
   `yes`; note it as YES. Quit GitPerseus with ⌘Q: the app quits at once,
   without a spinning cursor. Run `ps -o pid,ppid,command -p SHELL,YES`: a
   clean run prints only the header line `  PID  PPID COMMAND`. Run the
   leftovers command from the top of this file (Processes): it prints no line beyond
   the baseline of step 0.
20. [ ] With the terminal shown, click a changed file in the working changes (or in a
   commit's details). Its diff opens in the centre, over the graph; the bottom panel
   still shows the terminal with its session. Click **Operation log**, then click another
   file: the log stays shown and the diff in the centre shows the other file.
20a. [ ] The terminal takes no key while a dialog is open: in the terminal run `cat`
   (it echoes what you type). Click **Branch** in the toolbar so the name dialog opens,
   type `abc` and press Escape. The dialog closes; the terminal shows nothing new
   (no `abc`). Do the same while a confirmation is open (for example **↺** on a changed
   file, then Escape). Click in the terminal and press Ctrl-C to end `cat`.
21. [ ] Show the terminal and start a long build or output, for example
   `for i in $(seq 1 10); do seq 1 20000; sleep 1; done`. While it runs, click
   **Operation log** in the strip so the terminal is hidden, and wait until the output
   would have finished (about fifteen seconds). Click **Terminal**: the prompt is back
   and the last line before it is `20000`; scroll up: no part of the output is missing.
   Repeat once hiding it with the collapse button at the right of the strip instead,
   then clicking **Terminal**.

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
   commands of this session, newest first, each with its time and how it ended: how
   long it took (`120 ms`) for a command that succeeded, `exit 1` (its exit code) for
   one that failed, or `did not finish`. Click one: its output opens below it, in a
   region that scrolls.
2. [ ] Run a command that fails (for example, push with the network off, or delete a
   branch that is checked out in another worktree). An error notice appears with a
   **Show in operation log** link. Click it. The bottom panel opens on the operation
   log, with that command's entry marked, opened and scrolled into view. Switch to
   another tab: its bottom panel shows the operation log too (a followed link shows
   the log in every tab, and in the window with no tab, until you choose another
   member there). If a terminal was running in that tab, it is only hidden: click
   **Terminal** and its session is there with its output.
3. [ ] Click the collapse button at the right of the strip: the panel shrinks to its
   strip. Click it again: it opens on the same member.
4. [ ] Close every tab. The bottom panel's strip shows **Operation log** only, and the
   log is open below it (after step 3 the panel shows the log, expanded).

## 11. The login shell's environment

0. [ ] Started from the Dock or Finder (not a terminal), GitPerseus's Git commands see
   your login shell's tools: in a repository with a hook or signing that needs a tool
   from your shell's PATH (for example one installed with Homebrew), commit. It
   succeeds. No notice says the environment could not be read, and none says that Git
   cannot ask for passwords.

1. [ ] Quit GitPerseus. Add `sleep 10` as the first line of your login shell's profile
   file (`<your login shell's profile file, e.g. ~/.zprofile — fill in>`). Start
   GitPerseus and wait ten seconds.
2. [ ] A notice says, in plain words, that GitPerseus could not read your login shell's
   environment and that hooks, credential helpers and signing programs may not find
   their tools, with the reason below ("… did not answer within 5000 ms."). It shows
   no environment variable's value.
3. [ ] Fetch twice. The notice does not appear again. Dismiss it; it stays gone until
   GitPerseus is restarted.
4. [ ] Quit GitPerseus and remove the `sleep 10` line again.

## 12. Themes and settings

These are only visible in the real window.

1. [ ] Set the Mac to Dark. Click the settings button (⚙) at the right of the tab bar.
   A dialog shows Light, Dark and System, with System chosen, and the
   **Commits loaded per repository** field. Press Tab: focus moves from the chosen
   theme to the field, **Apply** and **Close**, and never leaves the dialog. Press Escape:
   the dialog closes and the settings button has the focus again.
2. [ ] With System chosen, switch the Mac between Light and Dark. GitPerseus follows at
   once, without a restart: the graph, the open diff editor, the conflict editor,
   dialogs, notices and the terminal all switch.
3. [ ] Choose Light while the Mac is Dark. Everything switches to light and stays light
   when the Mac changes. Choose Dark while the Mac is Light: everything is dark.
4. [ ] With Dark chosen and the Mac set to Light, quit GitPerseus and start it again.
   Watch the window as it opens: it never shows a light frame before the dark one. Do
   the same with Light chosen and the Mac set to Dark.
5. [ ] Make Git ask for a password: fetch from a remote whose credentials are not
   stored (see the milestone 5 smoke file for how). Right after clicking **Fetch**,
   open the settings dialog. When the password dialog appears above it, typing goes
   into the password field, and Escape refuses the password only: the settings dialog
   stays open and does not react. When the password dialog has closed, the chosen
   theme in the settings dialog has the focus again.
6. [ ] Quit GitPerseus. In `~/Library/Application Support/com.gitperseus.app/settings.json`,
   change the theme to `"Sepia"` and start GitPerseus. It opens with System chosen, and
   the tabs and the recent list are still there.
7. [ ] Open a repository with more than 1,000 commits, such as the history fixture.
   Scroll to the bottom of the graph. One line below the last row reads "Showing
   the newest 1,000 commits. Change the limit in Settings."
8. [ ] With that tab open, open the settings dialog. Use only the keyboard: press
   Tab to reach **Commits loaded per repository**, type `250`, and press Enter.
   The graph reloads at once, and its end line says 250. Type `100001` and
   press Enter. A message says to enter a whole number from 100 to 100,000, and
   the field still shows `100001`. Close the dialog; the limit stays 250.
9. [ ] Click a reference (in the references list) whose commit is older than the
   newest 250 commits. A notice says it is older than the newest 250 commits
   loaded and to raise the limit in Settings (it leaves by itself after 6 seconds and
   waits in the inbox under the bell). Quit GitPerseus, start it again, and
   open the settings dialog. The field shows `250`. Type `1000` and press Enter.

## 13. Nothing left running

1. [ ] Quit GitPerseus (⌘Q).
2. [ ] Run this command. No line may show a process started after the time you noted
   at the start:

   ```sh
   ps -axo pid,ppid,pgid,lstart,command | grep -E "[g]it |[s]sh |[p]erseus-askpass|[_]perseus_env_|[p]erseus"
   ```

3. [ ] Run the leftovers command from the top of this file (Processes). It prints no
   line beyond the baseline of step 0.

4. [ ] Delete the smoke folder: `rm -rf ~/Desktop/perseus-smoke-6`.

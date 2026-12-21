# Milestone 6 smoke check: terminal

A section for the milestone-6 checklist (a later task folds it in). About fifteen
minutes. You need one Git repository open in a tab, and the Terminal app (or
another terminal outside memegit) for the `ps` checks. Tick each box when you
see what it describes; if something looks different, write down what you saw.

How memegit's processes look in `ps`: the shell memegit starts is your login
shell's path followed by `-l`, for example `/bin/zsh -l` or
`/opt/homebrew/bin/fish -l`, and its parent id is memegit's (`pgrep -x memegit`
prints it). The shells of your own Terminal-app windows look different (`-zsh`,
with `login` as parent), so never count those. The steps below find memegit's
processes by the ids its shell prints, which works whatever your shell is.
After memegit has quit, anything it left behind has parent id 1; this command
lists such leftovers (a shell ending in `sh` run with `-l`, `yes`,
`sleep 1000`, or a `_memegit_env_` probe):

    ps -axo pid,ppid,command | awk '$2 == 1 && (($3 ~ /sh$/ && $4 == "-l" && NF == 4) || / yes$/ || /sleep 1000/ || /_memegit_env_/)'

On a machine with no leftovers it prints nothing.
An editor's built-in terminal also looks like `<shell> -l`, but its parent is
the editor, so this command does not list it; `ssh-agent -l` is not matched
either. A `_memegit_env_` line is the short-lived shell memegit starts to read
your login environment; ones left by earlier runs of memegit (for example a run
that was force-quit) may already be there. You may remove old ones with
`pkill -f '_memegit_env_'` (your choice; it is not needed for this check).

- [ ] 0. Baseline, before step 1 and with memegit not running: run the
  leftovers command once and note the lines it prints (often none). Each later
  run of it passes when it shows no line that was not in this baseline.

## Terminal

- [ ] 1. At the bottom of the window, click **Terminal**. The diff area is
  replaced by a terminal panel, and within a second your shell's prompt
  appears in it, with the cursor blinking in the panel.
- [ ] 2. Type `pwd` and press Return. It prints the repository's folder.
- [ ] 3. Type `which git` (and one tool you installed yourself, for example
  `which brew` or `which node`) and press Return. Each prints a path: the
  tools of your login shell are found.
- [ ] 4. Type `git log --oneline --graph --color -5` and press Return. The
  output is coloured, in colours that match memegit's theme.
- [ ] 5. Type `stty size` and press Return; note the two numbers. Make the
  window clearly wider and taller, run `stty size` again: both numbers grew.
- [ ] 6. Type `yes` and press Return. Lines of `y` scroll fast. While they do,
  click another commit in the graph: the app answers. After about five
  seconds press Ctrl-C: the scrolling stops and a prompt comes back. In
  Activity Monitor, memegit's memory did not keep climbing while `yes` ran.
- [ ] 7. Type `less README.md` (or `vim` with any file) and press Return. It
  fills the panel; arrows and Escape work inside it and do nothing else in
  the app. Press `q` (in vim: `:q` and Return). The prompt comes back with
  the earlier output intact.
- [ ] 8. Copy three lines of text from another app (for example three
  commands, each `echo one`, `echo two`, `echo three`). Click in the
  terminal and press ⌘V. The three lines are pasted as typed text (with
  bracketed paste, your shell shows them before running them).
- [ ] 9. Select some text in the terminal with the mouse and press ⌘C; paste
  it into another app: it is the text you selected.
- [ ] 10. Press ⌘Esc. Focus leaves the terminal (pressing Tab now moves
  through the app's controls).
- [ ] 11. Click **Terminal** to hide the panel, then again to show it. The
  same session is there, with its earlier output.
- [ ] 12. Type `exit` and press Return. The panel says **The shell has
  exited.** and offers **Start a new session**; nothing restarts by itself.
  Click **Start a new session**: a new prompt appears.
- [ ] 13. In memegit's terminal type `sleep 1000 & echo shell=$$ job=$!`
  and press Return (in fish: `sleep 1000 & echo shell=$fish_pid job=$last_pid`).
  Note the two numbers, here called SHELL and JOB. In the Terminal app run
  `ps -o pid,ppid,command -p SHELL,JOB` (with the numbers). It shows two
  lines: your shell with `-l` (its parent is memegit's id) and `sleep 1000`
  (its parent is SHELL). Close the repository's tab in memegit. Within a few
  seconds run the same `ps -o …` command again. A clean run prints only the
  header line `  PID  PPID COMMAND`.
- [ ] 14. Open the repository again, show the terminal, run
  `sleep 1000 & echo shell=$$ job=$!` again and note the new numbers. Quit
  memegit with ⌘Q. Run `ps -o pid,ppid,command -p SHELL,JOB` with them: only
  the header line. Run the leftovers command from the top of this section:
  it prints no line beyond the baseline of step 0.
- [ ] 15. Open the repository again and show the terminal. Type
  `echo hello` and press Return: the small output appears at once, in full.
- [ ] 16. Type `seq 1 200000` and press Return. The numbers scroll and the
  prompt comes back; scroll up a little: the last lines end at `200000`
  with no line missing or out of order just before it.
- [ ] 17. Start a long build or other long output, for example
  `for i in $(seq 1 30); do seq 1 20000; sleep 1; done`. While it runs,
  minimise memegit (⌘M) or cover it fully with another window for about
  ten seconds, then bring it back. The output may have come more slowly
  meanwhile, but nothing is stuck: it carries on, and when the prompt
  returns the last line is `20000`.
- [ ] 18. Run `seq 1 300000; exit` (a large output, then the shell exits).
  All of it is shown, ending at `300000`, and only then does the panel say
  **The shell has exited.** Typing in the panel now shows no error message.
  Click **Start a new session**.
- [ ] 19. Type `echo shell=$$` (fish: `echo shell=$fish_pid`), press Return
  and note the number SHELL. Type `yes` and press Return. While the lines
  scroll, in the Terminal app run `pgrep -P SHELL`: it prints the id of
  `yes`; note it as YES. Quit memegit with ⌘Q: the app quits at once,
  without a spinning cursor. Run `ps -o pid,ppid,command -p SHELL,YES`: a
  clean run prints only the header line `  PID  PPID COMMAND`. Run the
  leftovers command from the top of this section: it prints no line beyond
  the baseline of step 0.

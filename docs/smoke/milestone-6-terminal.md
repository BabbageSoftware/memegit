# Milestone 6 smoke check: terminal

A section for the milestone-6 checklist (a later task folds it in). About fifteen
minutes. You need one Git repository open in a tab, and the Terminal app (or
another terminal outside memegit) for the `ps` checks. Tick each box when you
see what it describes; if something looks different, write down what you saw.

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
- [ ] 13. Type `sleep 1000 &` and press Return. In the Terminal app run
  `ps -axo pid,ppid,command | grep -E 'sleep 1000|-zsh'` and note the ids.
  Close the repository's tab in memegit. Run the `ps` command again within
  a few seconds: the `sleep 1000` and the shell memegit started are gone.
- [ ] 14. Open the repository again, show the terminal, run `sleep 1000 &`
  again, and quit memegit with ⌘Q. Run the `ps` command again: nothing
  memegit started is left.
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
- [ ] 19. Type `yes` and press Return, and while the lines scroll quit
  memegit with ⌘Q. The app quits at once, without a spinning cursor. In the
  Terminal app run
  `ps -axo pid,ppid,command | grep -E 'yes$|-zsh|_memegit_env_' | grep -v grep`:
  no `yes`, no shell memegit started (its parent id would be 1 now) and no
  `_memegit_env_` line is left.

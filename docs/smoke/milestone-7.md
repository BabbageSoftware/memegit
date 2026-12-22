# Milestone 7 smoke check: the command palette and the status bar

This checks what only the real window shows of the command palette (Cmd+K) and the
status bar's receipts: keys reaching the right place, focus, VoiceOver, and layout. It
takes about thirty minutes. Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

You need:

- memegit built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/memegit.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- A small repository of your own with at least two commits, a second branch `feat`, a
  tag, one stash and one changed file. Make it in a folder for this session:
  `mkdir -p ~/Desktop/memegit-smoke-7`. Delete the folder at the end.
- A repository with a remote you may fetch from, for the fetch step (it may be the same).
- The large repository `target/fixtures/history` from the project, with the commit
  limit in Settings at 1,000. Do not commit in it.
- VoiceOver (Cmd+F5) for section 4.

## 1. Opening and closing

1. [ ] Open the small repository. Click a commit in the graph so the graph has focus,
   press **Cmd+K**: the palette opens over the window with the cursor in its input.
   Press **Esc**: it closes and focus is back on the graph.
2. [ ] Click in the commit message box, press **Cmd+K**: the palette opens and no "k"
   was typed into the message. **Esc** puts the cursor back in the message box.
3. [ ] Show the terminal (bottom panel), click in it, press **Cmd+K**: the palette
   opens. Close it with **Esc** and look at the shell: it received nothing (no "k", no
   new prompt line).
4. [ ] Open **Settings** (⚙) and press **Cmd+K**: nothing happens. Close Settings.
5. [ ] Start something that asks for confirmation (right-click the stash, **Drop stash
   0…**) and press **Cmd+K** while the confirmation shows: nothing happens. Cancel.
6. [ ] Click the **⌘K** button in the tab bar: the palette opens. Hover over it first:
   its tooltip says "Command palette (⌘K)".

## 2. Rows and steps

1. [ ] With an empty input the first actions are Fetch, Pull, Push, Commit…, New
   branch…, Stash changes…, and each action row shows its Git command on the right in
   a mono font (Fetch shows `git -c … fetch --all --prune --progress`). Hover the
   command: the tooltip shows it in full.
2. [ ] Type `reb`: **Rebase main onto…** is first, with "Reb" marked in the accent colour.
3. [ ] Type `merge into` and press **Enter**: step two says "Merge into main: choose a
   branch" and lists the branches and tags, not `main`. Press **Backspace** in the
   empty input: back to step one, with `merge into` still typed.
4. [ ] Type `feat`, move to the `feat` row in "Branches and tags", press **Tab**: the
   list shows the same items as right-clicking `feat` in the references panel, titled
   "feat: choose an action". **Esc** goes back, **Esc** again closes.
5. [ ] Type the name of the changed file and press **Enter**: its diff shows in the
   bottom panel, as clicking it in the working changes does.
6. [ ] Start a fetch and open the palette while it runs: write actions are greyed, and
   hovering one says `Wait for “Fetching …” to finish`. When the fetch ends they are
   enabled again without reopening the palette.

## 3. A confirmation from the palette

1. [ ] Click a commit in the graph, press **Cmd+K**, type `hard`, press **Enter** on
   **Reset main here: hard…**: the palette closes and the confirmation opens. Choose
   **Cancel**: nothing was reset and focus is back on the graph where it was.

## 4. VoiceOver

1. [ ] With VoiceOver on, open the palette: it is announced as "Command palette".
   After you stop typing, VoiceOver says how many results there are ("12 results",
   "1 result", "No results").
2. [ ] Up and Down arrows: VoiceOver reads the active row each time.
3. [ ] Enter on **Merge into main…**: VoiceOver says "Merge into main: choose a branch".

## 5. Commit search

1. [ ] Open `target/fixtures/history`, wait for the graph to finish loading, open the
   palette and type three or more letters of a word in a commit message. After a short
   pause a section headed "Commits in the newest 1,000 commits" appears. **Enter** on a
   row selects that commit in the graph and scrolls to it.

## 6. The status bar

1. [ ] Make a command fail (for example **Push** with no remote reachable, or Pull with
   a conflict): the receipt at the bottom shows the command in red with `exit 1`.
   Click it: the operation log opens at that entry.
2. [ ] Fetch a repository with a remote: the progress toast sits above the status bar,
   never over it.
3. [ ] Run several commands in a row: the status bar's height stays the same as
   receipts come (the window's content does not jump).

When done: quit memegit and delete `~/Desktop/memegit-smoke-7`.

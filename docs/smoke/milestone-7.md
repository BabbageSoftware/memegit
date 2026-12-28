# Milestone 7 smoke check: the command palette and the status bar

This checks what only the real window shows of the command palette (Cmd+K) and the
status bar's receipts: keys reaching the right place, focus, VoiceOver, and layout. It
takes about thirty minutes. Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- A small repository of your own with at least two commits, a second branch `feat`, a
  tag, one stash and one changed file. Make it in a folder for this session:
  `mkdir -p ~/Desktop/perseus-smoke-7`. Delete the folder at the end.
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
7. [ ] Click a commit so the graph has focus, press **Cmd+K**, then **Cmd+K** again:
   the palette closes and focus is back on the graph. Open it again, type `merge into`,
   press **Enter** (step two), then **Cmd+K**: it closes from step two as well.
8. [ ] Hold **Cmd+K** down for a second: the palette opens once and stays open (it
   does not flicker open and shut). Release, then press **Esc**.
9. [ ] Click a file in the working changes so its diff shows, click inside the diff
   text, press **Cmd+K**: the palette opens. **Esc** puts the cursor back in the diff.
10. [ ] Right-click a branch in the references panel so its menu shows, then press
    **Cmd+K**: the menu closes and the palette opens.
11. [ ] Switch the keyboard to an input method that composes (Japanese Kana or
    Pinyin), open the palette and type a word: while the candidate window shows,
    **Enter** picks the candidate (no row runs), the arrows move in the candidate
    window, **Esc** closes only the candidate window. **Cmd+K** during a composition
    does not close the palette. Switch the keyboard back.

## 2. Rows and steps

1. [ ] With an empty input the first actions are Fetch, Pull, Push, Commit…, New
   branch…, Stash changes…, and each action row shows its Git command on the right in
   a mono font (Fetch shows `git -c … fetch --prune --progress -- <remote>`: the small
   repository has no remote; in one that has, the active remote's name stands in place of
   `<remote>`). Hover the command: the tooltip shows it in full.
2. [ ] Type `reb`: **Rebase main onto…** is first, with "Reb" marked in the accent colour.
3. [ ] Type `merge into` and press **Enter**: step two says "Merge into main: choose a
   branch" and lists the branches and tags, not `main`. Press **Backspace** in the
   empty input: back to step one, with `merge into` still typed.
4. [ ] Type `feat`, move to the `feat` row in "Branches and tags", press **Tab**: the
   list shows the same items as right-clicking `feat` in the references panel, titled
   "feat: choose an action". **Esc** goes back, **Esc** again closes.
5. [ ] Type the name of the changed file and press **Enter**: its diff shows in the
   centre, over the graph, as clicking it in the working changes does.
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

1. [ ] Make a command fail: in the small repository (it has no remote), run
   `git remote add origin /nonexistent` in a terminal, then press **Push** in GitPerseus.
   The receipt at the bottom shows the push in red with `exit 128` (Git's code for a
   remote it cannot reach). Click it: the operation log opens at that entry. Then run
   `git remote remove origin`.
2. [ ] Fetch a repository with a remote: its progress sits at the left end of the status
   bar, and the bar's height stays the same.
3. [ ] Run several commands in a row: the status bar's height stays the same as
   receipts come (the window's content does not jump).
4. [ ] Make the window as narrow as it goes (950 points wide) and run a fetch: the
   receipt still shows its start, `…`, its end and the time on one line, and the
   branch at the left is still there.
5. [ ] The left side: on `main` with an upstream it shows `main ↑0 ↓0`; commit once
   and it shows `↑1`. On `feat` with no upstream it shows `feat` alone. Check out a
   tag (palette, **Check out a tag…**): it shows `detached at` and the commit's short
   id. In a new empty repository (`git init` in a fresh folder, then open it) it shows
   `main (no commits yet)`.
6. [ ] With VoiceOver on, move to the status bar's branch: it is read as "main, 1
   ahead, 0 behind", not as arrows.

When done: quit GitPerseus and delete `~/Desktop/perseus-smoke-7`.

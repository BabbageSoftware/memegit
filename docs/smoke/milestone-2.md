# Milestone 2 smoke check: history, commit details and diffs

About twenty minutes. Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

You need:

- A Mac with a Retina (2×) display, set to switch between Light and Dark in
  **System Settings → Appearance**.
- A large repository: the history fixture (`target/fixtures/history` in the
  project folder, made by `npm run fixtures`) or any repository with tens of
  thousands of commits.
- A small test repository with awkward files, made by pasting these lines into
  Terminal (they create `perseus-smoke` on the Desktop; delete it afterwards):

```sh
mkdir -p ~/Desktop/perseus-smoke && cd ~/Desktop/perseus-smoke && git init -q
printf 'hello\nworld\n' > notes.txt && git add . && git commit -qm "First commit"
head -c 4000 /dev/urandom > picture.bin
head -c 9000000 /dev/zero | tr '\0' 'x' | fold -w 100 > large.txt
seq 1 30000 > many-lines.txt
printf 'hello\nthere\nworld\n' > notes.txt
git add . && git commit -qm '<b>Not bold</b> & <script>alert(1)</script>

A second paragraph, with <i>tags</i> that stay as text.'
```

## Launch and appearance

- [ ] 0. Build the app if you have not since the last change: in the project
  folder, run `npm ci && npm run tauri build` (see `README.md`).
- [ ] 1. Quit GitPerseus if it is running and open it (double-click `GitPerseus.app` in
  the project's `target/release/bundle/macos` folder). Open the large repository
  with **Open…**.
  The graph shows its first rows within about a second.
- [ ] 2. With Appearance set to Light, look closely at the graph: lines, dots
  and text are sharp, not blurry or doubled, on the Retina display. The colours
  are GitPerseus's own (warm off-white background, orange accent).
- [ ] 3. Switch Appearance to Dark. Without restarting, the whole window turns
  dark, the graph redraws in its dark colours and stays sharp. Switch back to
  Light: it follows again.

## Scrolling the graph

- [ ] 4. Drag the graph's scrollbar slowly from the top to the bottom and back,
  then quickly. Rows may be blank for an instant while dragging fast, but no
  blank rows stay once you stop moving.
- [ ] 5. In the references list on the left, click a tag or branch whose commit
  is far down the newest 1,000 commits, and at once (before the graph scrolls to it) drag
  the scrollbar somewhere else. The graph stays where you dragged it: it is not
  pulled back to the reference afterwards.

## The commit limit

- [ ] 5a. In the large repository's tab, drag the scrollbar to the bottom. Below
  the last row, one line reads "Showing the newest 1,000 commits. Change the
  limit in Settings." It scrolls with the rows. Click the last row and press the
  Down arrow key. With VoiceOver on (⌘F5), the line is read out.
- [ ] 5b. In the references list, click a tag whose commit is older than the
  newest 1,000 commits. (In the history fixture, the tags far down the list
  are, for example `fixture/diff-2000`.) A notice says "That commit is older
  than the newest 1,000 commits loaded. Raise the limit in Settings to show
  it." The graph does not move and does not keep waiting. (The notice leaves
  by itself after 6 seconds; it waits in the inbox under the bell.)
- [ ] 5c. Type `needle` in **Search commits**. The count ends with "in the
  newest 1,000 commits".
- [ ] 5d. With the large repository's tab open, open Settings (⚙). In
  **Commits loaded per repository**, type `5000` and press Enter. The graph
  reloads at once: the end line now says 5,000, and the tag from 5b is shown
  when clicked again. Type `50` and press Enter: a message says to enter a
  whole number from 100 to 100,000, and the field still shows `50`. Set it back
  to `1000`.

## Tabs

- [ ] 6. Open the `perseus-smoke` repository too, so there are two tabs. Close
  and reopen the large repository's tab, and while its graph is still loading
  switch to the other tab and straight back. The graph finishes loading and
  shows its rows; nothing is blank or stuck.
- [ ] 6a. In the large repository's tab, scroll the graph far down, click a
  commit, drag the border between the graph and the right-hand pane to make the
  pane wider, and type a word in **Search commits**. Switch to the other tab and
  back. The graph is scrolled where you left it, the same commit is selected, the
  pane has the width you gave it, and the search still holds your word.

## Commit details

- [ ] 7. In `perseus-smoke`, before you click anything, the right-hand pane shows
  the working changes (none here: every file is committed). Click the newest
  commit. The right-hand pane shows its
  message, the author with date, its id and its parent, and the list of changed
  files: `large.txt`, `many-lines.txt`, `notes.txt`, `picture.bin`, each with a
  letter (A for added, M for modified).
- [ ] 8. The message reads literally `<b>Not bold</b> & <script>alert(1)</script>`:
  nothing is bold, no alert appears, and the second paragraph shows its `<i>`
  tags as text.

## Diffs

- [ ] 9. Click `notes.txt`. Its diff opens in the centre, over the graph. It
  shows `there` as an added line (tinted, with a `+` and a line number on the
  right-hand number column only), and `hello` and `world` as unchanged lines
  with both line numbers. The tint and the numbers follow Light and Dark
  (repeat step 3 with the diff open).
- [ ] 10. Click `picture.bin`. The panel says it is a binary file and shows no
  editor.
- [ ] 11. Click `large.txt`. The panel says the file is too large to compare and
  gives its size (about 9.1 MB), with no editor.
- [ ] 12. Click `many-lines.txt`. The panel says only the first 20,000 lines are
  shown; the lines below that notice scroll smoothly to line 20,000.
- [ ] 13. Click the **×** at the top right of the diff, which covers the graph. The
  diff closes and the graph shows again as it was.
- [ ] 14. Open a diff again, then click a branch or tag in the left panel that is on a
  different commit (the graph is covered while a diff is open). The diff closes and
  the right-hand pane shows only the new commit's files.

## Selecting quickly

- [ ] 15. In the large repository, click a branch in the left panel, then one of its
  commit's files in the right panel so its diff shows. Then reach the references from
  the keyboard (a click on a reference line does not give it the keyboard's focus): click
  in the empty **Filter references** field at the top of the left panel, and press
  **Tab** until the focus ring is on a branch line (past the `LOCAL` heading). Now drive
  the selection from the keyboard, quickly, about ten times: **Enter** selects the
  focused reference's commit, then **Tab** (twice where the line has a `⋯` button after
  it) reaches the next reference line. While the selection moves, the right-hand pane
  never shows the files of a commit other than the one highlighted, and no diff from an
  earlier commit appears. When you stop, the pane shows the highlighted commit's
  details. Click one of its files: its own diff appears.
- [ ] 16. In the large repository, select a commit that changes a big file (in
  the history fixture, the commit tagged `fixture/diff-2000` and its file
  `data/big.txt`; elsewhere, any commit with a file of thousands of changed
  lines). Click the file and, immediately, before its diff appears, click a branch
  or tag in the left panel that is on another commit (no key reaches another commit
  from the file line while the diff covers the graph). No diff appears for the newly
  selected commit (its files are listed and none is chosen), and the previous
  commit's diff is never shown under it, not even for an instant. Repeat three times.
  On a fast machine the diff may appear before you can click: the guard against this
  race (`diffRequest` in `CommitDetails`, unchanged) is also covered by the unit tests
  "a newer selection never shows an older commit's files or diff" and "a late
  rejection of an older request changes nothing on screen" in
  `src/features/commit/CommitDetails.test.tsx`.
- [ ] 17. With a diff open, click two branches or tags in the left panel quickly,
  alternating, about ten times. The panel ends showing nothing stale: either no diff,
  or the diff of a file you clicked in the commit now highlighted.

## A repository folder that disappears

- [ ] 18. With `perseus-smoke` open in its tab, a commit selected and a diff
  showing, move the `perseus-smoke` folder to the Trash in Finder. Within a few
  seconds the window says the repository is no longer available and that its
  folder was moved or deleted, and to close the tab; the graph, details and diff
  panel are gone, and no error messages keep appearing.
- [ ] 19. Switch to the other tab and back. The `perseus-smoke` tab still says
  the repository is no longer available. Close the tab with its **×**.
  (Put the folder back from the Trash, or empty it, afterwards.)

## How it felt

- [ ] 20. Nothing froze, flickered, or showed garbled text. Diffs appeared about
  as soon as you clicked. Note anything that felt slow or looked wrong.

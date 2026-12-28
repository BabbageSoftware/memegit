# Milestone 13 smoke check: priority branches

This checks what only the real window shows of priority branches: the order and numbers in
the left panel, the dialog, and the lanes of the graph. It takes about twenty-five minutes.
Tick each box when you see what it describes. If something looks different, write down
what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A bare repository to act as the remote and a clone with `main`, `develop` and a feature,
  made in a terminal:

  ```sh
  mkdir -p ~/pb-smoke && cd ~/pb-smoke
  git init -q --bare -b main remote.git
  git clone -q remote.git work && git clone -q remote.git other
  cd work
  git commit -q --allow-empty -m base && git push -q origin main
  git switch -q -c develop && git commit -q --allow-empty -m "develop 1"
  git switch -q -c feature/login && git commit -q --allow-empty -m "login 1"
  git switch -q develop && git commit -q --allow-empty -m "develop 2"
  git switch -q main && git commit -q --allow-empty -m "main 1" && git push -q
  git switch -q feature/login && git commit -q --allow-empty -m "login 2"
  git worktree add -q ../work-develop develop
  cd ..
  ```

  `work` is opened in GitPerseus, with `feature/login` checked out; `main` and `origin/main` are
  at `main 1`. `other` is where you push from to give `main` something new; `work-develop`
  is a second worktree of the same repository, with `develop` checked out.

## 1. Choosing two branches

- [ ] Open `~/pb-smoke/work`. Under `LOCAL` the branches are by name (`develop`,
  `feature/login`, `main`), with no numbers and no empty space before the names.
- [ ] Right-click `main`: the menu ends with a separator, `Make main a priority branch` and
  `Priority branches…`. Choose `Make main a priority branch`. `main` moves to the top of
  `LOCAL` with `1` before its name; the other names move right by the same width, so all the
  names start in one column. In the graph `main`'s commits are in the leftmost lane.
- [ ] Right-click `develop` (checked out in `work-develop`): its menu ends the same way.
  Choose `Make develop a priority branch`: it comes second, with `2`, and its commits take
  the second lane.
- [ ] Right-click `main` again: the entry now reads `Remove main from the priority branches`.
  Close the menu with Escape.
- [ ] Right-click `main` and choose `Switch to main`. On the current branch's highlighted
  line (now `main`'s) the number is as readable as the name (not faded); on the other lines
  it is the muted colour of the ahead and behind counts. Switch back to `feature/login` the
  same way.
- [ ] With VoiceOver on (Cmd+F5), move to `main`'s line: it is read as `Priority 1 main …`.

## 2. The dialog, and reordering

- [ ] Press Cmd+K, type `priority`, choose `Priority branches…`. A dialog titled `Priority
  branches` shows the help line `The first is the most significant: on top in the list,
  leftmost in the graph.`, the rows `1 main` and `2 develop`, each with an up arrow, a down
  arrow and a cross, then `Add a branch:` with a picker, then `Done`. There is no Cancel.
- [ ] `main`'s up arrow and `develop`'s down arrow are greyed out.
- [ ] Press `develop`'s up arrow. At once, behind the dialog, `develop` is first under
  `LOCAL` with `1` and `main` second with `2`, and in the graph `develop`'s lane is the
  leftmost. The keyboard focus stays on `develop`'s row (on its down arrow).
- [ ] Using only Tab, Shift+Tab, Space and Enter: move `main` back to the top, open the
  picker, choose `feature/login` (it is added at the end as `3`, and the picker no longer
  offers it), then remove it with its cross. Focus never leaves the dialog.
- [ ] Hover each arrow and cross: its tip names the branch (`Move main up`, `Remove main
  from the priority branches`).
- [ ] Press Escape: the dialog closes and focus returns to where it was.

## 3. Lanes

- [ ] In a terminal: `cd ~/pb-smoke/work && git switch -q feature/login && git commit -q
  --allow-empty -m "login 3"`. The newest commit is on `feature/login`, yet `main` keeps the
  leftmost lane and `develop` the second; `feature/login` is to their right.
- [ ] Choose the `Current branch` chip above the graph, then `Mine`: in each, the priority
  branches shown keep their lanes, the first leftmost.
- [ ] Back on `All`. Click the commit `develop 1` in the graph: it is selected and its
  details show. Open the dialog and press `develop`'s up arrow: behind the dialog the graph
  is rebuilt with `develop`'s lane leftmost, and `develop 1` is still the selected commit,
  its details still shown. Press `main`'s up arrow, then `Done`: `develop 1` is still
  selected.
- [ ] In a terminal: `cd ~/pb-smoke/other && git pull -q && git commit -q --allow-empty -m
  "main from other" && git push -q`. Press Fetch. `main`'s line under `LOCAL` shows `↓1`, and
  the fetched commit `main from other` is already in the leftmost lane, in `main`'s colour,
  above `main 1` (labelled `origin/main`, not `main`).
- [ ] Right-click `main` and choose `Pull main` (its tip says fast-forward only: `main` is not
  checked out here). The `main` label moves up onto `main from other`, the `↓1` is gone, and
  the commit stays in the leftmost lane.
- [ ] Open the dialog and remove both names. The panel is by name again with no number
  slot, and the graph is as it was before section 1 (the newest commit's branch leftmost).

## 4. Rename, undo, missing branches

- [ ] Make `main` and `develop` priority branches again. Rename `develop` to `dev` from its
  menu: `dev` keeps `2` and its lane. Press Cmd+Z and undo the rename: `develop` is back,
  with `2`.
- [ ] Open the dialog and keep it open. In a terminal: `git -C ~/pb-smoke/work branch -m
  develop gone-for-now`. Within a moment the dialog's `develop` row says `no such branch`
  with no number, `main` keeps `1`, and `develop`'s arrows and cross still work. The left
  panel shows no number on `gone-for-now`. Rename it back in the terminal: `develop` shows
  `2` again.
- [ ] In a terminal: `for i in $(seq 1 16); do git -C ~/pb-smoke/work branch b$i; done`.
  Add `b1`, `b2`, … from the dialog's picker until the list holds sixteen names: the picker
  greys out. Right-click a branch not on the list: `Make NAME a priority branch` is greyed
  out with the tip `The priority list is full (16 branches).` Remove the `b` names again.

## 5. Quit, reopen, two tabs

- [ ] Quit GitPerseus and start it again: `work`'s priority branches and their order are as you
  left them, in the panel and the graph.
- [ ] Open `~/pb-smoke/work-develop` in a second tab: its panel shows the same priority
  branches in the same order. In that tab move `develop` up; switch to the `work` tab: its
  panel and graph show the new order.
- [ ] While a fetch or push runs, the priority entries in a branch's menu and the dialog's
  buttons still work.

## 6. Gates

- [ ] `npm run check` exits 0; `cargo bench -p perseus-core --bench graph -- --gate` reports
  every gate `PASS` or `pass`.

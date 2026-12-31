# Milestone 12 smoke check: push and pull on each branch

This checks what only the real window shows of `Push NAME` and `Pull NAME` on every local
branch (design `docs/superpowers/specs/2026-12-23-branch-push-pull-design.md`): where the
entries are, what their tips say, that a branch that is not checked out is pushed and pulled
without touching the files you are working on, the two refusals of a pull, the force offer,
and Undo. It takes about thirty minutes. Tick each box when you see what it describes. If
something looks different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- Terminal.

## 1. A repository with branches to push and pull

In Terminal run these lines as they are. They make `bpp`, cloned from `bpp-origin.git`,
with `main` (checked out), `feat` (tracks `origin/feat`), `solo` (no upstream) and `other`
(tracks `fork/other`, a second remote). `bpp-theirs` stands for someone else.

```sh
mkdir -p ~/Desktop/perseus-smoke-12 && cd ~/Desktop/perseus-smoke-12
git init -q --bare -b main bpp-origin.git
git init -q --bare -b main bpp-fork.git
git clone -q bpp-origin.git bpp-theirs && cd bpp-theirs
git config user.name "Smoke Them" && git config user.email them@example.com
git commit -q --allow-empty -m "One" && git push -q origin main
git switch -q -c feat && git commit -q --allow-empty -m "Feat one" && git push -q origin feat
cd .. && git clone -q bpp-origin.git bpp && cd bpp
git config user.name "Smoke Me" && git config user.email me@example.com
git remote add fork ../bpp-fork.git
git branch -q feat --track origin/feat
git switch -q -c solo && git commit -q --allow-empty -m "Solo" && git switch -q main
git switch -q -c other && git commit -q --allow-empty -m "Other" && git push -q -u fork other
git switch -q main
echo "work in progress" > wip.txt
```

Open `bpp` in GitPerseus (**Open…**). Keep a Terminal open in `~/Desktop/perseus-smoke-12/bpp`.

1. [ ] **Every local branch has them.** Click the `⋯` at the end of the `feat` line under
   `LOCAL`. Between `Rebase main onto feat` and `New branch from feat…`, set off by a line
   above and below, are `Pull feat` and `Push feat`. Press **Esc**. Right-click the `main`
   line: its menu starts with `Pull main` and `Push main`, then a line, then
   `New branch from main…` and `Rename main…`. Press **Esc**.
2. [ ] **Not on remote branches, tags or stashes.** Right-click `origin/feat` under
   `REMOTE`: no `Pull` or `Push` entry. Press **Esc**.
3. [ ] **The same entries on a graph label.** Right-click the `feat` label in the graph: the
   menu has `Pull feat` and `Push feat` in the same place as in step 1. Press **Esc**.
4. [ ] **The tips.** In the `⋯` menus, hold the pointer on each entry in turn:
   - `Pull feat`: `Pull feat from origin into feat (fast-forward only)`;
   - `Push solo`: `Push solo to origin and make the remote branch its upstream`;
   - `Push other`: `Push other to origin/other; its upstream stays fork/other`;
   - `Pull main`: `Pull main from origin into the current branch, as your Git settings say
     (merge or rebase)`, the toolbar's `Pull` tip, word for word;
   - `Push main`: `Push main to origin/main`, the toolbar's `Push` tip, word for word.
5. [ ] **The palette.** Press **Cmd+K** and type `push a`: `Push a branch…` is listed. Press
   **Enter**: the list offers only the local branches (`feat`, `main`, `other`, `solo`).
   Press **Esc** twice.

## 2. Push a branch that is not checked out

1. [ ] **Push solo.** Choose `Push solo` from its `⋯` menu. The status bar's receipt reads
   `Push solo` with the command `git … push --progress --porcelain --no-follow-tags
   --set-upstream -- origin refs/heads/solo:refs/heads/solo`. `origin/solo` appears under
   `REMOTE`. The title bar and the `HEAD` chip still show `main`; `wip.txt` is still listed
   in the working changes. In Terminal, `git config branch.solo.remote` prints `origin`.
2. [ ] **Its upstream elsewhere is kept.** Choose `Push other`. `origin/other` appears. In
   Terminal, `git config branch.other.remote` still prints `fork`.
3. [ ] **Nothing to undo.** Hover the newest step in the timeline: `Push other` cannot be
   undone (it left this machine), as the toolbar's Push.

## 3. Pull a branch that is not checked out

In Terminal (the other clone publishes to `feat`):

```sh
cd ../bpp-theirs && git commit -q --allow-empty -m "Feat two" && git push -q origin feat && cd ../bpp
```

1. [ ] **A fast-forward.** Choose `Pull feat`. The `feat` label in the graph moves up to
   `Feat two`, together with `origin/feat`. The receipt reads `Pull feat`. `HEAD` is still on
   `main` and `wip.txt` is still in the working changes, unchanged.
2. [ ] **Undo.** Press **Cmd+Z**. The dialog's lines read `Moves feat back to …, where it was
   before the pull.` and `What the pull fetched stays.`. Confirm: `feat` is back on
   `Feat one`; `origin/feat` stays on `Feat two`.
3. [ ] **Diverged.** In Terminal:
   `git switch -q feat && git commit -q --allow-empty -m "Mine" && git switch -q main`.
   Choose `Pull feat`. A notice reads
   `feat cannot be pulled without switching to it: it and origin/feat have each got commits the other lacks. Switch to feat, then pull.`
   and `feat` stays on `Mine`.
4. [ ] **Ahead.** In Terminal:
   `git switch -q solo && git commit -q --allow-empty -m "Solo two" && git switch -q main`.
   Choose `Pull solo`. A notice reads
   `solo is already ahead of origin/solo: there is nothing to pull.` and `solo` stays on
   `Solo two`.
5. [ ] **The current branch.** Choose `Pull main` from the `main` line's menu: it runs as
   the toolbar's Pull does (receipt `Pull main`, `git … pull --progress`).

## 4. Force push a branch that is not checked out

1. [ ] **Rejected.** With `feat` diverged from section 3, step 3, choose `Push feat`. A notice reads
   `Pushing feat was refused. The push was refused: origin/feat has commits that this branch does not have. …`
   with a `Force push…` button. `HEAD` is still `main`.
2. [ ] **The confirmation names it.** It opens by itself (press `Force push…` if it does
   not): the confirmation is titled `Force push feat to origin/feat?` and names
   `--force-with-lease`. Press `Cancel`.
3. [ ] **Withdrawn when the branch moves.** In Terminal: `git branch -f feat origin/feat`.
   The notice's offer goes away (or pressing it asks nothing).

## 5. Without a remote

1. [ ] In Terminal: `git remote remove fork && git remote remove origin`. Open the `⋯` menu
   of `feat`: `Pull feat` and `Push feat` are dimmed; their tip reads
   `Add a remote first: the plus beside REMOTE`.

## 6. Gates

1. [ ] In the project folder, `cargo bench -p perseus-core -- --gate` ends with every gate
   line `PASS` or `pass`.

# Milestone 16 smoke check: the graph shows where the remote is

This checks what only the real window shows of Part 5 of the design
(`docs/superpowers/specs/2026-12-24-panel-nesting-and-origin-pills-design.md`): a remote
branch's pill starts with its server's icon, and a local branch's pill carries a server's icon
only when its counterpart on that remote is on the same commit, in which case the remote's pill
folds into it on that row. It takes about twenty minutes and needs no network: the remotes'
addresses name GitHub and GitLab, but Git is told to use local folders in their place. Tick each
box when you see what it describes. If something looks different, write down what you saw next
to the step.

This replaces two steps of `milestone-14-remote-icons.md`: there, step 3 (`origin/main` beside
`main` has no mark) and step 8 (a push gives the pill its mark) still hold, but the reason is now
"same commit", not "exists on the remote".

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- VoiceOver (Cmd+F5) for section 4.
- Three bare repositories and a clone, made in a terminal. `insteadOf` sends every fetch and
  push for the GitHub and GitLab addresses to the local folders, so nothing leaves the Mac:

  ```sh
  rm -rf ~/op-smoke && mkdir ~/op-smoke && cd ~/op-smoke
  git init -q --bare -b main gh.git && git init -q --bare -b main fork.git && git init -q --bare -b main gl.git
  git init -q -b main work && cd work
  git config user.name "Smoke Me" && git config user.email me@example.com
  git config url."$HOME/op-smoke/gh.git".insteadOf git@github.com:me/app.git
  git config url."$HOME/op-smoke/fork.git".insteadOf git@github.com:fork/app.git
  git config url."$HOME/op-smoke/gl.git".insteadOf https://gitlab.com/me/app.git
  git remote add origin git@github.com:me/app.git
  git commit -q --allow-empty -m base && git push -q -u origin main
  git switch -q -c fix/typo && git commit -q --allow-empty -m "Fix the typo" && git push -q -u origin fix/typo
  git switch -q main
  cd ..
  ```

## 1. Same commit: one folded pill

1. [ ] Open `~/op-smoke/work` in GitPerseus. On the `base` row of the graph there is one pill for
   the branch, `✓ main`, ending with GitHub's mark (the cat) in the pill's text colour. There is
   no separate `origin/main` pill on that row.
2. [ ] On the `Fix the typo` row: one pill, `fix/typo`, ending with GitHub's mark. No
   `origin/fix/typo` pill beside it.
3. [ ] Rest the pointer on the `✓ main` pill for a moment: a card shows `✓ main` with the mark
   and, under it, `On origin (github.com)`. The card lists no `origin/main` pill.
4. [ ] Right-click the `fix/typo` pill's mark: the local branch's menu opens; press Escape.
   Double-click the pill on its mark: GitPerseus switches to the local branch `fix/typo` at once
   (the `✓` moves to it), never to `origin/fix/typo`. Then double-click the `main` pill to
   switch back: the `✓` is on `main` again. The steps below need `main` checked out.
5. [ ] In the left panel, under REMOTE → `origin`, the lines `main` and `fix/typo` are there as
   before: their tip, menu and drag are unchanged.

## 2. Local ahead of its remote: two pills, on two rows

6. [ ] In a terminal: `cd ~/op-smoke/work && git commit -q --allow-empty -m "Local only"`.
7. [ ] In the graph, the `Local only` row has `✓ main` with **no** mark. The `base` row now has
   an outlined, muted pill that starts with GitHub's mark, then `origin/main`. This is the
   owner's case: the graph shows where origin is.
8. [ ] The `origin/main` pill's mark is in the pill's text colour, to the left of the name, and
   the name is not overlapped by it.
9. [ ] Double-click the `origin/main` pill, on its mark: nothing happens, as before (its local
   branch, `main`, is already the current one). Its right-click menu is the remote branch's.
10. [ ] Push from GitPerseus (the toolbar's Push). When it is done, the `base` row has no
    `origin/main` pill and `✓ main` on `Local only` ends with GitHub's mark again; no restart, no
    click needed.

## 3. Two remotes on the same server, one behind

11. [ ] In a terminal:

    ```sh
    cd ~/op-smoke/work
    git remote add fork git@github.com:fork/app.git && git push -q fork main
    git commit -q --allow-empty -m "Ahead of origin" && git push -q fork main
    ```

12. [ ] On the `Ahead of origin` row: one pill, `✓ main`, with one GitHub mark (the fork's);
    no `fork/main` pill. On the row below it, `Local only`: an outlined pill that starts with
    GitHub's mark, then `origin/main`.
13. [ ] Rest the pointer on `✓ main`: the card shows the pill with one mark and one line,
    `On fork (github.com)`. No `On origin` line.
14. [ ] Rest the pointer on the `origin/main` pill: no card shows (nothing is cut on that row and
    the pill carries no local marks).

## 4. What a screen reader hears

15. [ ] With VoiceOver on, click the `Ahead of origin` row: it says the summary, then
    `main, on fork`. Click the `Local only` row: it says only the summary.

## 5. Other servers, `origin/HEAD`, a removed remote

16. [ ] In a terminal:

    ```sh
    cd ~/op-smoke/work
    git remote add lab https://gitlab.com/me/app.git && git push -q lab fix/typo
    git remote set-head origin main
    git update-ref refs/remotes/gone/old main~1
    ```

17. [ ] The `fix/typo` pill ends with GitHub's mark then GitLab's (the fox), one per kind of
    server; its card has `On origin (github.com)` then `On lab (gitlab.com)`.
18. [ ] No `origin/HEAD` pill appears anywhere in the graph (Git's `origin/HEAD` only points at
    `origin/main`, and GitPerseus does not list it), and nothing else changed on `main`'s row.
19. [ ] The `gone/old` pill (a branch of no configured remote) starts with the generic server
    glyph (a box), then `gone/old`.
20. [ ] Tags (`git tag v1 main` in the terminal) and other worktrees' pills look as before:
    no server icon.

## 6. Narrow columns and themes

21. [ ] Drag the branch column's edge to its narrowest. A remote pill first on its row keeps its
    mark and shortens its name with `…`; resting on the row shows the card with the full name, the
    mark first. A remote pill that is not first and does not fit whole is counted in the row's
    `+N`, mark and all; no mark is ever drawn outside the column.
22. [ ] A folded row (`✓ main` with its mark) at the narrowest column shows no `+1` for the folded
    remote branch.
23. [ ] Switch the theme (light and dark): in both, every remote pill's mark takes the pill's
    muted text colour and reads clearly; the local pills' marks take their pill's text colour.

## 7. Speed

24. [ ] Open a large repository with many remote branches (for example the `history` fixture,
    `npm run fixtures`, with a remote added and fetched). Scroll the graph fast top to bottom: it
    stays smooth, as before this change. Moving the pointer over the branch column shows cards as
    before, with no stutter.

When done: `rm -rf ~/op-smoke`.

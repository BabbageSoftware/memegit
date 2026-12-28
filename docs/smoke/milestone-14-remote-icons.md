# Milestone 14 smoke check: remote icons

This checks what only the real window shows of remote icons: each remote's server icon in
the left panel, and the server's mark inside the graph pill of a local branch that is on a
remote. It takes about fifteen minutes and needs no network: the remotes' addresses name
GitHub and GitLab, but Git is told to use local folders in their place. Tick each box when
you see what it describes. If something looks different, write down what you saw next to
the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- Three bare repositories and a clone, made in a terminal. `insteadOf` sends every fetch and
  push for the GitHub and GitLab addresses to the local folders, so nothing leaves the Mac:

  ```sh
  mkdir -p ~/ri-smoke && cd ~/ri-smoke
  git init -q --bare -b main gh.git && git init -q --bare -b main gl.git && git init -q --bare -b main disk.git
  git init -q -b main work && cd work
  git config url."$HOME/ri-smoke/gh.git".insteadOf git@github.com:me/app.git
  git config url."$HOME/ri-smoke/gl.git".insteadOf https://gitlab.com/me/app.git
  git remote add origin git@github.com:me/app.git
  git commit -q --allow-empty -m base && git push -q -u origin main
  git switch -q -c fix/typo && git commit -q --allow-empty -m "Fix the typo" && git push -q -u origin fix/typo
  git switch -q -c feature/login && git commit -q --allow-empty -m wip
  git tag v1 main
  cd ..
  ```

## A pushed branch and an unpushed one

1. [ ] Open `~/ri-smoke/work` in GitPerseus. In the left panel, under REMOTE, the line `origin`
   starts with GitHub's mark (the cat), in the panel's text colour; then `origin`, then
   `active`.
2. [ ] Rest the pointer on the `origin` line: its tip is `git@github.com:me/app.git`, as
   before. Nothing else is new on the line.
3. [ ] In the graph, the pill `main` ends with GitHub's mark, after the name, in the pill's
   text colour. The pill `origin/main` beside it has no mark.
4. [ ] The pill `fix/typo` ends with GitHub's mark. The ticked pill `✓ feature/login` (the
   current branch) has none: it is not pushed.
5. [ ] The tag `v1` has no mark. The left panel's branch lines under LOCAL have no marks.
6. [ ] Rest the pointer on the `main` pill for a moment: a card shows `main` with the mark
   and, under it, `On origin (github.com)`.
7. [ ] Rest it on the `feature/login` row: no card shows (nothing is cut, nothing is pushed).
8. [ ] Push `feature/login` from GitPerseus (the toolbar's Push). When it is done, its pill
   carries GitHub's mark; no restart, no click needed.
9. [ ] Switch the theme (light and dark): in both, every mark takes its pill's text colour and
   reads clearly at the pill's size. No mark keeps a colour of its own.

## A second remote on another host, and one on this Mac

10. [ ] In a terminal:

    ```sh
    cd ~/ri-smoke/work
    git remote add lab https://gitlab.com/me/app.git && git push -q lab fix/typo
    git remote add disk ~/ri-smoke/disk.git && git push -q disk fix/typo
    ```

    In GitPerseus, the REMOTE list shows `disk`, `lab` and `origin`: `lab` starts with GitLab's
    mark (the fox), `disk` with the app's plain server glyph (two stacked boxes).
11. [ ] The pill `fix/typo` ends with GitHub's mark, then the server glyph, then GitLab's: one
    icon per kind of server, `origin` (the active remote) first, then the panel's order.
12. [ ] Rest the pointer on the `fix/typo` row: the card lists, under the pill,
    `On origin (github.com)`, `On disk`, `On lab (gitlab.com)`, in that order.
13. [ ] Double-click the `lab` line (or choose `Make lab the active remote` in its menu). The
    pill's icons then start with GitLab's mark and the card's first line is
    `On lab (gitlab.com)`. Make `origin` the active remote again the same way.

## A narrow graph column

14. [ ] Drag the branch column's edge (the header's resize handle) to its narrowest. The pill
    `fix/typo` is cut: its name ends with `…`, but all its icons stay whole. Where there
    is no room for another pill, `+N` follows.
15. [ ] Rest the pointer on that row: the card shows every pill in full, `fix/typo` with its
    three icons, and the `On …` lines under it.

## Screen reader

16. [ ] Turn on VoiceOver (Command-F5). Move to the `origin` line in the left panel: it reads
    `origin, on GitHub`; `disk` reads only `disk`.
17. [ ] Select the `base` row in the graph: VoiceOver reads its summary, then
    `main, on origin`. In a terminal, run
    `cd ~/ri-smoke/work && git switch -q -c scratch && git commit -q --allow-empty -m scratch`;
    select the new `scratch` row: only its summary is read.

Clean up: `rm -rf ~/ri-smoke`.

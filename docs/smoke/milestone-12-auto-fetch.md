# Milestone 12 smoke check: auto fetch

This checks what only the real window shows of auto fetch: a background fetch every
interval that is invisible until it has something to say. It takes about thirty minutes.
Tick each box when you see what it describes. If something looks different, write down
what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A bare repository to act as the remote and two clones of it, made in a terminal:

  ```sh
  mkdir -p ~/af-smoke && cd ~/af-smoke
  git init -q --bare -b main remote.git
  git clone -q remote.git work && git clone -q remote.git other
  cd other && git commit -q --allow-empty -m base && git push -q origin main && cd ..
  cd work && git pull -q && cd ..
  ```

  `work` is opened in GitPerseus; `other` is where you push from to give it something new.
- A second repository with no remote: `git init -q ~/af-smoke/lonely`.

## 1. The setting

- [ ] Open Settings. Below the commit limit a line reads `Fetch automatically every [60]
  seconds`, the field showing `60`, with the help line `0 turns it off. A background fetch
  never asks for a password and never interrupts what you are doing.`
- [ ] Type `5` and press Enter: the field shows `10`. Type `9000` and press Tab: it shows
  `3600`. Type `soon` and press Enter: `Enter a whole number of seconds: 0, or from 10 to
  3600.` appears and the field keeps `soon`.
- [ ] Set it to `10` and close Settings.

## 2. Nothing new: nothing happens

- [ ] Open `~/af-smoke/work`. Stage a file and commit it, so the status bar shows that
  commit's receipt.
- [ ] Open the operation log. Wait one minute (six background fetches). No new line
  appears; the graph does not flicker; the status bar still shows the commit's receipt; no
  toast appears; nothing shows at the left end of the status bar; no button greys out.
- [ ] Hover Fetch: its tip ends with a second line `Last fetched HH:MM`, the time of the
  last background fetch (within the last ten seconds).

## 3. Something new: the window updates

- [ ] In a terminal: `cd ~/af-smoke/other && git commit -q --allow-empty -m new && git push -q`.
- [ ] Within ten seconds `origin/main` moves in the graph and the left panel, and `↓1`
  appears on `main`, as after pressing Fetch.
- [ ] The operation log has one new line `git -c … fetch --prune --progress -- origin`
  marked `automatic`. The status bar still shows the commit's receipt. Cmd+Z still offers
  to undo the commit.
- [ ] In a terminal, push a branch, then delete it: `git push -q origin HEAD:refs/heads/tmp`,
  wait for `origin/tmp` to appear, open its menu (right-click) and keep it open, then
  `git push -q origin :tmp`. Within ten seconds the line goes; choosing an entry of the open
  menu fails with Git's words in a notification, and nothing else breaks.

## 4. Never in the way

- [ ] Make a change and click Commit (or Stage) at the moment a background fetch runs
  (repeat a few times): the write always goes ahead at once; nothing says "Wait for"; the status bar's left end
  shows your write, never the background fetch.

## 5. Failure

- [ ] In a terminal: `cd ~/af-smoke/work && git remote set-url origin https://github.com/perseus-smoke/does-not-exist.git`.
- [ ] Within ten seconds one notification `Auto fetch failed for work` appears, with Git's
  output and `Show in operation log`; no password dialog appears; the status bar shows
  `Auto fetch failing` in red, and the receipt of your last step is still beside it.
- [ ] Wait thirty seconds: no further notification; the operation log keeps one automatic
  failed line, its time moving forward (replaced, not repeated).
- [ ] After the second failure, click the notification's `Show in operation log`: the
  operation log opens on the streak's current line (not "no longer kept").
- [ ] `git remote set-url origin ~/af-smoke/remote.git`. Within ten seconds `Auto fetch
  failing` goes.
- [ ] Set it failing again, then press Fetch by hand once the address is fixed: `Auto fetch
  failing` goes at once.
- [ ] `git remote set-url origin http://10.255.255.1/x.git` (an address that never answers):
  thirty seconds later the notification appears with `The remote did not answer within 30
  seconds.` (or Git's own words); a second tab's background fetches go on meanwhile once
  you switch to it.

## 6. Active tab, hidden window, by hand, off

- [ ] Quit and relaunch: the window comes up first; the restored active tab, last fetched
  more than ten seconds ago, is fetched just after (its tip's `Last fetched` shows the time
  of the last fetch before the relaunch until then).
- [ ] Open `~/af-smoke/lonely` (no remote): nothing is fetched and nothing is logged.
- [ ] Switch back to `work` after more than ten seconds: the tip's `Last fetched` time jumps
  to now (a catch-up fetch at once).
- [ ] Minimise the window for a minute, push something from `other`, and restore it: the
  graph updates within a second or two of the window coming back, not before.
- [ ] Press Fetch by hand: the tip's time is now, and no background fetch follows for ten
  seconds.
- [ ] Set the interval to `0`: push from `other`; nothing arrives until you press Fetch.

## 7. Gates

- [ ] `npm run check` exits 0; `cargo bench -p perseus-core -- --gate` reports every gate
  `PASS` or `pass`.

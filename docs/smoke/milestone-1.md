# Milestone 1 smoke check: open repositories in tabs

About ten minutes, plus the build. You need two folders that are Git repositories (any projects
you work on) and one ordinary folder that is not (for example, a new empty folder
on the Desktop). Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

## Build

- [ ] 0. In a terminal, in the project folder, run `npm ci && npm run tauri build`
  (see `README.md`, "Building the app"). It ends without an error and the app is at
  `target/release/bundle/macos/GitPerseus.app`.

## Launch

- [ ] 1. Quit GitPerseus if it is running. Open GitPerseus: in Finder, go to the
  project's `target/release/bundle/macos` folder and double-click `GitPerseus.app`.
  (The app is not signed: if macOS refuses to open it, Control-click it, choose
  **Open**, then **Open** again.)
- [ ] 2. The GitPerseus window appears within about a second. It shows the name
  **GitPerseus** and a version number in the middle. Along the top, from the left:
  the tabs (none yet), then **Open…**, **New…** and **Clone…**, and **⚙** at the
  far right. No error message is shown.

## Open a repository with the folder dialog

- [ ] 3. Click **Open…**. A folder picker titled "Open Repository" appears.
- [ ] 4. Click **Cancel**. The picker closes and nothing changes: no tab, no
  error message.
- [ ] 5. Click **Open…** again, choose your first repository folder, and click
  **Open**. A tab with the folder's name appears at the top. Below it, a header line
  shows the folder's name and its current branch, and under that the repository's
  workspace (references on the left, the commit graph in the middle, the working
  changes on the right).

## A second tab

- [ ] 6. Click **Open…**, choose your second repository folder, and click
  **Open**. A second tab appears to the right of the first and is selected; the
  header and the workspace now show the second repository.
- [ ] 7. Click the first tab. The header and the workspace switch back to the
  first repository. Click the second tab: they switch again.
- [ ] 8. Click **Open…** and choose the first repository again. No third tab
  appears; the first tab is selected instead.

## A folder that is not a repository

- [ ] 9. Click **Open…** and choose the ordinary folder. No tab is added. A
  message near the top says that the folder is not a Git repository. Click the
  **×** at the end of the message: it disappears.

## Close and relaunch

- [ ] 10. With both tabs open, select the second tab. Quit GitPerseus (GitPerseus menu,
  then Quit, or Command-Q).
- [ ] 11. Open GitPerseus again (step 1). Both tabs come back in the same order,
  and the second tab is selected.
- [ ] 12. Close the second tab with the **×** on it. Nothing is running in it, so
  it closes without a question. The first tab is selected and its repository is
  shown.
- [ ] 13. Close the remaining tab. The window shows **GitPerseus** in the middle
  again, with your two repositories listed under it as recent repositories.
- [ ] 14. Click one of the recent repositories. It opens in a tab.
- [ ] 15. Quit GitPerseus and open it again. Exactly the one tab from step 14 comes
  back.

## How it felt

- [ ] 16. Nothing froze, flickered, or showed garbled text. Note anything that
  felt slow or looked wrong.

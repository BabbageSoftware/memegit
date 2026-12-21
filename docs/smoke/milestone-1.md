# Milestone 1 smoke check: open repositories in tabs

About ten minutes. You need two folders that are Git repositories (any projects
you work on) and one ordinary folder that is not (for example, a new empty folder
on the Desktop). Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

## Launch

- [ ] 1. Quit memegit if it is running. Open memegit: in Finder, go to the
  project's `target/release` folder and double-click `memegit`. (A Terminal
  window may open behind it; leave it open.)
- [ ] 2. The memegit window appears within about a second. It shows the name
  **memegit** and a version number in the middle, and **Open…** and **New…** at
  the top right. No error message is shown.

## Open a repository with the folder dialog

- [ ] 3. Click **Open…**. A folder picker titled "Open Repository" appears.
- [ ] 4. Click **Cancel**. The picker closes and nothing changes: no tab, no
  error message.
- [ ] 5. Click **Open…** again, choose your first repository folder, and click
  **Open**. A tab with the folder's name appears at the top, and the middle of
  the window shows the folder's name and its current branch.

## A second tab

- [ ] 6. Click **Open…**, choose your second repository folder, and click
  **Open**. A second tab appears to the right of the first and is selected; the
  middle of the window now shows the second repository.
- [ ] 7. Click the first tab. The middle of the window switches back to the
  first repository. Click the second tab: it switches again.
- [ ] 8. Click **Open…** and choose the first repository again. No third tab
  appears; the first tab is selected instead.

## A folder that is not a repository

- [ ] 9. Click **Open…** and choose the ordinary folder. No tab is added. A
  message near the top says that the folder is not a Git repository. Click the
  **×** at the end of the message: it disappears.

## Close and relaunch

- [ ] 10. With both tabs open, select the second tab. Quit memegit (memegit menu,
  then Quit, or Command-Q).
- [ ] 11. Open memegit again (step 1). Both tabs come back in the same order,
  and the second tab is selected.
- [ ] 12. Close the second tab with the **×** on it. The first tab is selected
  and its repository is shown.
- [ ] 13. Close the remaining tab. The window shows **memegit** in the middle
  again, with your two repositories listed under it as recent repositories.
- [ ] 14. Click one of the recent repositories. It opens in a tab.
- [ ] 15. Quit memegit and open it again. Exactly the one tab from step 14 comes
  back.

## How it felt

- [ ] 16. Nothing froze, flickered, or showed garbled text. Note anything that
  felt slow or looked wrong.

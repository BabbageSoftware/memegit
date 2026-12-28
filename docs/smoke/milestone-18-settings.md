# Milestone 18 smoke check: the settings screen

This checks, in the real window, Part 1 of
`docs/superpowers/specs/2026-12-24-settings-screen-and-add-remote-design.md`: the settings
fill the window, with a navigation column on the left and one section on the right, and the
open repository's Git flow settings are a section of their own. The check takes about
fifteen minutes. Tick each box when you see what it describes. If something looks
different, write down what you saw next to the step.

Everything GitPerseus writes goes into `/tmp/mg18-settings`, which the steps make and delete.
Nothing here contacts GitHub unless you press a GitHub button yourself.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see `README.md`).
  The app is `target/release/bundle/macos/GitPerseus.app`. Revert `src-tauri/Cargo.toml`
  afterwards if the build changed it.
- A test repository:

  ```sh
  rm -rf /tmp/mg18-settings && mkdir -p /tmp/mg18-settings && cd /tmp/mg18-settings
  git init -q -b main app && cd app && git commit -q --allow-empty -m first
  ```

## With no repository open

1. [ ] Start GitPerseus with no tab open (close any tabs). Press the gear (`Settings`) in the
   tab bar. The settings fill the whole window. On the left: `Close` with an arrow, then
   the heading `Preferences` with `General`, `Appearance` and `GitHub`, each with its icon.
   There is no `This repository` group.
2. [ ] `General` is marked (a shaded background) and the right side has the heading
   `General`. The rows read, top to bottom: `Auto fetch` (`every [60] seconds`, and under
   it `0 turns it off. A background fetch never asks for a password and never interrupts
   what you are doing.`), `Commits loaded per repository` (a field and `Apply`), `Merging`
   (`Fast-forward merges when possible` and its help) and `Default pull` (three choices).
   Each label sits on the left, right-aligned; its control on the right.
3. [ ] The keyboard focus is on `General`. Press the Down arrow: `Appearance` is marked
   and shown. Down again: `GitHub`. Up: `Appearance`.
4. [ ] In `Appearance`, the row `Theme` offers Light, Dark and System, with
   `System follows the system’s appearance.` under them. Choose Dark: the whole app turns
   dark at once. Choose System again.
5. [ ] Go to `General`. Type `5` in `Commits loaded per repository` and press Enter:
   `Enter a whole number from 100 to 100,000.` shows under the field. Type `5000` and do
   not press Enter. Choose `Appearance`, then `General`: the field still says `5000`.
   Press `Apply`.
6. [ ] Press Tab repeatedly: the focus goes round `Close`, the entries and the shown
   section's controls, and never leaves the settings. Press Escape: the settings close and
   the gear has the focus again.

## The GitHub section

7. [ ] Open the settings and choose `GitHub`. The row `Account` shows a card: with no
   account, `Connect to GitHub` (or, in a build without sign-in, `GitHub sign-in is not set
   up in this build.`); connected, `Connected as LOGIN`, `Disconnect` and `HTTPS to
   github.com uses this sign-in.`. Connected, the row `SSH key` shows either `Generate an
   SSH key and add it to GitHub`, or `SSH key added to GitHub` with its fingerprint and
   `Remove key`. Close the settings.
8. [ ] If an account is connected, press the profile button at the right end of the
   toolbar: the settings open with `GitHub` marked and shown, and the focus on `GitHub`.
   Close them and open them with the gear: they open at `General`.

## This repository: Git flow

9. [ ] Open `/tmp/mg18-settings/app` (`Open…`). Open the settings: under `Preferences`
   there is the group `This repository`, with `app` under it and the entry `Git flow`.
10. [ ] Choose `Git flow`. Under `Branches`: `Production` (`main`) and `Development`
    (`develop`, with `develop does not exist yet: it is created from main.`). Under
    `Prefixes`: `Feature`, `Release`, `Hotfix` and `Version tag`. The button reads
    `Set up git flow`.
11. [ ] Type `main` in `Development`: `The production and development branches must be two
    different branches.` shows under it and the button is greyed. Type `develop` again.
12. [ ] Press `Set up git flow`. The settings stay open. The operation log (behind the
    settings) has `Creating develop`, then `Setting up git flow`. The section's button now
    reads `Save`, and the note under `Development` is gone. In a terminal,
    `git -C /tmp/mg18-settings/app config --get gitflow.branch.develop` prints `develop`.
13. [ ] Change `Hotfix` to `fix/` and press `Save`. In a terminal,
    `git -C /tmp/mg18-settings/app config --get gitflow.prefix.hotfix` prints `fix/`.
14. [ ] Close the settings. Open the command palette and run `Git flow settings…` (or the
    Git flow menu of the toolbar): the Git flow dialog opens as before, with the same
    fields, now showing `fix/`. Cancel it.

Clean up: close the tab, then `rm -rf /tmp/mg18-settings`.

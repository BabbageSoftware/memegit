# Settings

This page lists everything memegit keeps for itself between runs: the settings file and each of
its fields, and what is kept elsewhere. How to change a setting is on
[../user/settings.md](../user/settings.md). How saves are ordered and locked is on
[../architecture/state-and-events.md](../architecture/state-and-events.md#the-settings-and-how-they-are-saved).

## The settings file

- **Where:** `settings.json` in the app's configuration folder (`app_config_dir`). The app's
  identifier is `com.memegit.app` (`src-tauri/tauri.conf.json`), so on macOS the file is
  `~/Library/Application Support/com.memegit.app/settings.json`.
- **Format:** JSON, written pretty-printed (`serde_json::to_vec_pretty`).
- **How it is written** (`settings::save`): to `settings.json.tmp` in the same folder, then
  renamed over `settings.json`. The folder is created when missing. Every save reaches the
  disk (`sync_all`) before the rename, except a save whose only change is the active tab
  (`needs_sync`), which is written with the next save or at exit.
- **When it is written:** a setting changed on the settings screen, a priority list changed,
  a tab opened or closed, a recent repository added. A failed setting change fails the
  command and changes nothing. A failed save of the tabs is kept for the run and said:
  `Your open tabs and recent repositories could not be saved. memegit keeps them for this run
  and tries again the next time a tab opens or closes or a setting changes.`
- **How it is read** (`settings::read`, once at launch):
  - No file: every default.
  - A file that is not settings (not JSON, or a field of the wrong kind where the table below
    says "whole file"): renamed `settings.json.bad` in the same folder, and every default is
    used. If the rename fails, the copy is lost; launch goes on.
  - Any other read error (no permission, an I/O error): the file is left as it is, the run
    uses the defaults and saves nothing, and says once: `Settings could not be read, so this
    run uses the defaults and saves nothing. Your settings file is unchanged.`
  - A missing field gets its default. A field the app does not know is ignored.
- **Measurement mode** (`AppState::without_settings`) reads and writes no settings file; a
  change made in it lasts for the run.

## Fields

| Key | Type | Default | Allowed | A value outside it, read from the file |
| --- | --- | --- | --- | --- |
| `theme` | string | `"System"` | `"System"`, `"Light"`, `"Dark"` | any other value, of any kind: `"System"`; the rest of the file is kept |
| `recent` | list of strings | `[]` | working tree paths, most recent first; at most 10 (`RECENT_LIMIT`) | not a list of strings: whole file set aside as `settings.json.bad` |
| `open_tabs` | list of strings | `[]` | working tree paths of the open tabs, in tab order | not a list of strings: whole file set aside |
| `active_tab` | whole number ≥ 0 | `0` | an index into `open_tabs` | not a whole number ≥ 0: whole file set aside; an index past the tabs restored: the nearest restored tab to its left |
| `graph_commit_limit` | number | `1000` | 100 to 100,000 | a number: rounded and clamped to the nearest end; anything else: `1000`; the rest is kept |
| `merge_fast_forward` | boolean | `false` | `true`, `false` | anything but `true`: `false`; the rest is kept |
| `pull_mode` | string | `"FfIfPossible"` | `"FfIfPossible"`, `"FfOnly"`, `"Rebase"` | any other value: `"FfIfPossible"`; the rest is kept |
| `auto_fetch_seconds` | number | `60` | `0` (off), or 10 to 3600 | a number: rounded; 0 stays 0, any other is clamped to 10..3600; anything else: `60`; the rest is kept |
| `priority_branches` | object: path to list of strings | `{}` | per repository, at most 16 local branch names | not an object: `{}`; a key whose value is not a list: dropped; in a list, strings that are not branch names, repeats after the first and names past the 16th: dropped; a list left empty: dropped; the rest is kept |

The 10-entry limit of `recent` is applied when a repository is opened (`AppState::open`),
which puts it first and cuts the list to 10. A longer list read from the file is kept as it is
until then.

### What each field does, where it is changed, and what reads it

| Key | Changed on screen | Command | Read by |
| --- | --- | --- | --- |
| `theme` | **Settings** › **Appearance** › **Theme**: `Light`, `Dark`, `System` | `settings_set_theme` | `setup` in `lib.rs` sets the window's appearance from it before the web view paints; `settings/theme.ts` (`startTheme`) sets `data-theme` |
| `recent` | none: opening a repository adds it | `repo_open_dialog`, `repo_open_recent` and the other commands that open a repository | `session_restore` answers it; the window's `Recent repositories` list when no tab is open, and the palette's **Repositories** section |
| `open_tabs`, `active_tab` | none: opening, closing and choosing tabs | `session_restore`, `repo_close`, `tab_activate` | the first `session_restore` of a run reopens the saved tabs |
| `graph_commit_limit` | **Settings** › **General** › **Commits loaded per repository**, with **Apply** or Enter | `settings_set_graph_commit_limit` | every graph started; a change restarts every open tab's graph with a new generation |
| `merge_fast_forward` | **Settings** › **General** › **Merging**: **Fast-forward merges when possible** | `settings_set_merge_fast_forward` | `AppState::fast_forward`, the one source for every merge the app runs and its forecast |
| `pull_mode` | **Settings** › **General** › **Default pull**: `Pull (fast-forward if possible)`, `Pull (fast-forward only)`, `Pull (rebase)` | `settings_set_pull_mode` | a pull sent with no mode (the toolbar's **Pull**); the **Pull options** menu marks it `(default)` |
| `auto_fetch_seconds` | **Settings** › **General** › **Auto fetch**: `every [ ] seconds`, applied with Enter or on leaving the field | `settings_set_auto_fetch_seconds` | the auto fetch timer (`auto_fetch.rs`), read at launch and told at once of a change; it fetches the active tab's repository |
| `priority_branches` | a local branch's menu: `Make <name> a priority branch`, `Remove <name> from the priority branches`, and `Priority branches…` | `priority_branches_set` | `priority_branches`: the order of branches in the left panel and the graph ([../user/branches.md](../user/branches.md#priority-branches)) |

A `priority_branches` key is the repository's canonical common Git folder, so every worktree
of one repository shares one list. A branch renamed in the app keeps its place on the list
(`rename_priority_branch`).

### What a value outside the range does when it comes from the screen

The settings screen and the commands check values before they are saved. Here a value is
refused or clamped; the file is never set aside.

| Setting | On the screen (`settings/GeneralSection.tsx`) | In the command (`state.rs`) |
| --- | --- | --- |
| Commits loaded per repository | not a whole number from 100 to 100,000: refused, left as typed, `Enter a whole number from 100 to 100,000.` | outside 100 to 100,000: refused, `The number of commits loaded must be from 100 to 100,000.`; the same value again restarts nothing |
| Auto fetch | not a whole number: refused, left as typed, `Enter a whole number of seconds: 0, or from 10 to 3600.`; above 3600: sent as 3600 | 1 to 9: saved as 10; the field then shows the value saved |
| Priority branches | the add entry is disabled at 16: `The priority list is full (16 branches).` | a name that is not a branch name, or more than 16 names: refused, nothing changes (`The priority list holds at most 16 branches.`); repeats dropped after that check |
| Theme, Merging, Default pull | radio buttons and a checkbox: no other value can be chosen | the types allow no other value |

A control acts only while the settings screen is the top layer (`top`). A change takes
effect once the core has saved it; there is no **Save** button.

## Kept elsewhere

| What | Where | Changed by |
| --- | --- | --- |
| The active remote of a repository | `memegit.activeRemote` in the repository's own Git configuration ([git-config.md](git-config.md#written-to-the-repositorys-configuration)) | the remote's menu, adding a remote, removing the active remote |
| Git flow's branches and prefixes | `gitflow.*` in the repository's own Git configuration ([git-config.md](git-config.md#written-to-the-repositorys-configuration)) | **Settings** › **This repository** › **Git flow**, and the `Set up git flow` dialog |
| The app's SSH key | `ssh/memegit_ed25519` and `ssh/memegit_ed25519.pub` in the app's configuration folder (`github::key`) | **Settings** › **GitHub** ([../user/github.md](../user/github.md)) |
| The GitHub token | the login Keychain, never the settings file or Git's configuration ([../architecture/github.md](../architecture/github.md#where-the-token-lives-and-where-it-may-go)) | connecting and disconnecting GitHub |

The GitHub token is not a setting.

## Not kept between runs

- The window's size and position: the window opens at 1280 × 800, at least 950 × 600
  (`tauri.conf.json`). No window state is saved.
- Pane widths, the selected commit, scroll positions, the search query, the open diff, the
  bottom panel's state, folded folders and remotes: kept in memory per tab for the run
  ([../architecture/state-and-events.md](../architecture/state-and-events.md#how-the-interface-holds-state)).
  The interface uses no `localStorage`, `sessionStorage` or IndexedDB.
- The operation log, the undo timeline and pull request facts: in memory only.

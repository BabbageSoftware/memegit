# Settings

This page lists everything GitPerseus keeps for itself between runs: the settings file and each of
its fields, and what is kept elsewhere. How to change a setting is on
[../user/settings.md](../user/settings.md). How saves are ordered and locked is on
[../architecture/state-and-events.md](../architecture/state-and-events.md#the-settings-and-how-they-are-saved).

## The settings file

- **Where:** `settings.json` in the app's configuration folder (`app_config_dir`). The app's
  identifier is `com.gitperseus.app` (`src-tauri/tauri.conf.json`), so on macOS the file is
  `~/Library/Application Support/com.gitperseus.app/settings.json`.
- **Format:** JSON, written pretty-printed (`serde_json::to_vec_pretty`).
- **How it is written** (`settings::save`): to a new, randomly named file in the same folder
  (`.perseus-<12 hex digits>.tmp`, through the core's `create_temp`), created only if nothing has
  that name, so the new file is never a symbolic link (a link at that name is not followed) and
  two running copies of the app never write into one file; then renamed over `settings.json`. A
  failed save removes that file. The folder itself is used as it is: a folder that is a symbolic
  link is followed. When `settings.json` is a symbolic link, a read follows it, and a save
  replaces the link with a plain file and leaves what it pointed to unchanged. The folder is
  created when missing. Every save reaches the disk (`sync_all`) before the rename, except a save
  whose only change is the active tab (`needs_sync`), which is written with the next save or at
  exit.
- **When it is written:** a setting changed on the settings screen; a priority list changed,
  by hand, by a branch rename that keeps the branch's place, or by git flow setup; a tab
  opened or closed; a recent repository added; a restore that drops a saved path that is no
  longer a repository from `recent`; and at exit (`save_at_exit`), when a change is not
  written yet. A failed setting change fails the command and changes nothing. A failed save of
  the tabs is kept for the run and said:
  `Your open tabs and recent repositories could not be saved. GitPerseus keeps them for this run
  and tries again the next time a tab opens or closes or a setting changes.`
- **How it is read** (`settings::read`, once at launch):
  - First, the temporary files of saves that never ended (the app was ended between making one
    and renaming it) are removed: each entry of the folder whose name is exactly
    `.perseus-<12 lowercase hex digits>.tmp`, that is a regular file (a symbolic link is neither
    followed nor removed), and that was last modified more than an hour ago, so the file of a save
    another running copy has in flight is never taken. A failure to list or remove is ignored.
  - No file: every default.
  - A file that is not settings (not JSON, or a field of the wrong kind where the table below
    says "whole file"): renamed `settings.json.bad` in the same folder, and every default is
    used. If the rename fails, the file stays as `settings.json`, launch goes on, and the
    run's first save replaces it.
  - Any other read error (no permission, an I/O error): the file is left as it is, the run
    uses the defaults and saves nothing, and says once: `Settings could not be read, so this
    run uses the defaults and saves nothing. Your settings file is unchanged.`
  - A missing field gets its default. A field the app does not know is ignored.
- **Carried over from memegit** (`carry_over.rs`, at launch before the read, not in
  measurement mode): while the app's folder has no `settings.json` (nothing at that name, a link
  included), the folder `com.memegit.app` beside it (the app's folder before its rename, up to
  0.2.2; the parent resolved with no link in it) is read:
  - its `settings.json`, opened without following a link anywhere in its path, a regular file of
    at most 4 MiB (`MAX_OLD_SETTINGS`), parsed by the same `settings::parse` as the app's own
    file (each field checked as the table below says, an unknown field dropped), then written
    to the app's folder by `settings::save`;
  - the SSH key pair `ssh/memegit_ed25519` and `.pub` in memegit's key folder, carried by
    `github::key::carry` when the app has no key file of its own: each half a regular file reached
    with no link, the private one at most 16 KiB and in OpenSSH's format, the public one one
    `ssh-ed25519` line of at most 4 KiB; written as a new key is (folder `0700`, files `0600`).
  - When: at every start while the app's folder has no `settings.json`. An old settings file that
    was refused, or a key carried with no old settings file, still ends the step with the
    defaults written, so in practice it runs once; a `settings.json` deleted later (the whole
    folder, say) makes the next start carry again. With an old folder that holds neither file,
    nothing is written and the look is repeated at each start. Anything that fails is skipped
    and the launch goes on; a refused or unwritten old file is said on standard error.
  - Interrupted: the key's files are synced before they take the key's names, and the key's
    folder after (Unix); the settings file is synced before its rename, and the folder after
    (Unix). So the settings file, the mark that the step is done, never reaches the disk before
    the key. A start stopped in the middle is finished by the next: `key::carry` first removes the
    pending files of a process that has ended and a public half alone whose bytes are the ones a
    carry writes; a settings temporary file is removed by the settings read, as any other.
  - Not carried: the GitHub sign-in (memegit's secret store item `com.memegit.app.github` is never
    read), `settings.json.bad`, the crash log, leftover temporary files, the web view's data. The
    old folder is never written.
- **Measurement mode** (`AppState::without_settings`) reads and writes no settings file; a
  change made in it lasts for the run. The auto fetch timer is off in it (`lib.rs`).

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
| `priority_branches` | object: path to list of strings | `{}` | per repository, at most 16 entries: local branch names and patterns (with `*` or `?`) | not an object: `{}`; a key whose value is not a list: dropped; in a list, entries that are not strings, strings that are neither branch names nor accepted patterns (`priority_glob::is_entry`) and repeats after the first are dropped, and the list stops once 16 entries are kept; a list left empty: dropped; the rest is kept |
| `auto_resolve_conflicts` | boolean | `true` | `true`, `false` | anything but `false` (a string `"false"`, `0`, `null` included): `true`; the rest is kept |

The 10-entry limit of `recent` is applied when a repository is opened (`AppState::open`),
which puts it first and cuts the list to 10. A longer list read from the file is kept as it is
until then.

### What each field does, where it is changed, and what reads it

| Key | Changed on screen | Command | Read by |
| --- | --- | --- | --- |
| `theme` | **Settings** › **Appearance** › **Theme**: `Light`, `Dark`, `System` | `settings_set_theme` | `setup` in `lib.rs` sets the window's appearance from it before the web view paints; `settings/theme.ts` (`startTheme`) sets `data-theme` |
| `recent` | none: opening a repository adds it | `repo_open_dialog`, `repo_open_recent` and the other commands that open a repository | `session_restore` answers it; the window's `Recent repositories` list when no tab is open, and the palette's **Repositories** section |
| `open_tabs`, `active_tab` | none: opening, closing and choosing tabs | `session_restore`, `repo_close`, `tab_activate`, and the commands that open a repository (`repo_open_dialog`, `repo_open_recent`, `repo_init_dialog`, `clone`) | the first `session_restore` of a run reopens the saved tabs |
| `graph_commit_limit` | **Settings** › **General** › **Commits loaded per repository**, with **Apply** or Enter | `settings_set_graph_commit_limit` | every graph started; a change restarts every open tab's graph with a new generation |
| `merge_fast_forward` | **Settings** › **General** › **Merging**: **Fast-forward merges when possible** | `settings_set_merge_fast_forward` | `AppState::fast_forward`, the one source for every merge the app runs and its forecast |
| `pull_mode` | **Settings** › **General** › **Default pull**: `Pull (fast-forward if possible)`, `Pull (fast-forward only)`, `Pull (rebase)` | `settings_set_pull_mode` | a pull sent with no mode (the toolbar's **Pull**); the **Pull options** menu marks it `(default)` |
| `auto_fetch_seconds` | **Settings** › **General** › **Auto fetch**: `every [ ] seconds`, applied with Enter or on leaving the field | `settings_set_auto_fetch_seconds` | the auto fetch timer (`auto_fetch.rs`), read at launch and told at once of a change; it fetches the active tab's repository |
| `priority_branches` | a local branch's menu: `Make <name> a priority branch`, `Remove <name> from the priority branches`, and `Priority branches…`; also set up git flow (below) | `priority_branches_set`; `flow_setup` | `priority_branches`: the order of branches in the left panel and the graph ([../user/branches.md](../user/branches.md#priority-branches)) |
| `auto_resolve_conflicts` | **Settings** › **General** › **Conflicts**: **Resolve conflicts automatically** | `settings_set_auto_resolve_conflicts` | the interface, through `settings_get`, each time a merge, rebase, cherry-pick, revert or pull it ran stops with conflicts ([../user/auto-resolve.md](../user/auto-resolve.md)); no command reads it |

A `priority_branches` key is the repository's canonical common Git folder, so every worktree
of one repository shares one list. A branch renamed in the app keeps its place on the list
(`rename_priority_branch`); a pattern is never rewritten.

A pattern is saved as the string typed, in the same list as the names. memegit 0.2.2 and earlier
(GitPerseus was called memegit up to 0.2.2) keep only the entries that are branch names when they
read the file: a pattern is dropped on reading (the other entries of its list are kept, and a list
left empty is dropped), and the next time such a version saves the settings the pattern is gone
from the file.

Setting up git flow (`flow_setup`) adds to the repository's list, at the end: the production
branch, then the development branch. Each is added only when it is not on the list already (by
name, or matched by a pattern on the list), was
not named by git flow's settings before, and while the list holds fewer than 16
(`add_to_priority`, `commands/flow.rs`). A failure to save this is printed to standard error and
does not fail the setup.

### What a value outside the range does when it comes from the screen

The settings screen and the commands check values before they are saved. Here a value is
refused or clamped; the file is never set aside.

| Setting | On the screen | In the command (`state.rs`) |
| --- | --- | --- |
| Commits loaded per repository | (`settings/GeneralSection.tsx`) not a whole number from 100 to 100,000: refused, left as typed, `Enter a whole number from 100 to 100,000.` (the numbers in the system's number format, `toLocaleString`) | outside 100 to 100,000: refused, `The number of commits loaded must be from 100 to 100,000.` (fixed text); the same value again restarts nothing |
| Auto fetch | (`settings/GeneralSection.tsx`) not a whole number: refused, left as typed, `Enter a whole number of seconds: 0, or from 10 to 3600.`; above 3600: sent as 3600 | 1 to 9: saved as 10; the field then shows the value saved |
| Priority branches | at 16 entries, the branch menu's `Make <name> a priority branch` (`actions/refActions.ts`) and the `Priority branches…` dialog's `Add a branch:` list and `Add a pattern:` field are disabled: `The priority list is full (16 branches).` When the list already stands for 16 branches, the same three are disabled with `16 branches are priority branches already. Remove a name or a pattern under Priority branches… first.` The dialog refuses a pattern already on the list at its field (`This pattern is already on the list.`) and asks `priority_pattern_check` before it adds one, showing a refusal at the field | refused, nothing changes: more than 16 entries, checked first (`The priority list holds at most 16 branches.`); a name that is not a branch name (`That is not a branch name.`, `check_priority_names`); a pattern of more than 255 bytes (`A pattern is at most 255 bytes long.`, checked before anything else of it), with more than 8 wildcards (`A pattern takes at most 8 wildcards (* or ?).`), or that is not a branch name once every `*` and `?` is replaced by `x` (`A pattern has the form of a branch name with * or ? in it, like release/*.`), in fixed sentences that do not repeat the pattern (`check_priority_pattern`); a name not on the list before whose branch exists but would get no place (`16 branches are priority branches already. Remove a name or a pattern under Priority branches… first.`, `NO_PLACE`); repeats dropped after the entry checks |
| Theme, Merging, Default pull, Conflicts | radio buttons and checkboxes: no other value can be chosen | the types allow no other value |

A control acts only while the settings screen is the top layer (`top`). A change takes
effect once the core has saved it; there is no **Save** button.

## Kept elsewhere

| What | Where | Changed by |
| --- | --- | --- |
| The active remote of a repository | `perseus.activeRemote` in the repository's own Git configuration ([git-config.md](git-config.md#written-to-the-repositorys-configuration)); while it is absent, the `memegit.activeRemote` the app wrote before its rename ([git-config.md](git-config.md#read)) | the remote's menu, adding a remote, renaming a remote, removing the active remote |
| Git flow's branches and prefixes | `gitflow.*` in the repository's own Git configuration ([git-config.md](git-config.md#written-to-the-repositorys-configuration)) | **Settings** › **This repository** › **Git flow**, and the `Set up git flow` dialog |
| The app's SSH key | `ssh/perseus_ed25519` and `ssh/perseus_ed25519.pub` in the app's configuration folder (`github::key`) | **Settings** › **GitHub** ([../user/github.md](../user/github.md)) |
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

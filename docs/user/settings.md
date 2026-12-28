# Settings

Settings cover how GitPerseus fetches, how much history it loads, how it merges and pulls, whether it
resolves conflicts automatically, and how it looks.
For every setting, its default and its range, see [All settings](../reference/settings.md).

## Open settings

1. Choose the gear in the tab bar, or choose "Settings" in the
   [command palette](command-palette.md).
   The settings fill the window down to the status bar.
2. Choose a section on the left.
3. Choose **Close**, or press Escape, to go back.

With the section list focused, the Up and Down arrows move between sections.

The list has two groups:

- **Preferences**: **General**, **Appearance** and **GitHub**.
- **This repository**, followed by the tab's name: **Git flow**.
  This group shows only while a repository tab is active.

A change takes effect as soon as GitPerseus has saved it.
There is no **Save** button for the whole screen.

## General

### Auto fetch

The row reads "every [60] seconds".
GitPerseus fetches in the background at that interval.
Only the repository of the active tab is fetched.

1. Type a number of seconds.
2. Press Enter, or leave the field.

Under the field: "0 turns it off. A background fetch never asks for a password and never interrupts
what you are doing."

The interval is 0, or from 10 to 3600 seconds.
A number from 1 to 9 is saved as 10.
A number above 3600 is saved as 3600.
The field then shows the value that was saved.
Anything that is not a whole number shows "Enter a whole number of seconds: 0, or from 10 to 3600."
and is not saved.

Background fetches pause while the GitPerseus window is hidden.
While the active repository's background fetches are failing, the status bar shows
"Auto fetch failing" in red.
One notification says "Auto fetch failed for <repository>", with Git's output.

### Commits loaded per repository

This is how many commits the graph loads, newest first.
The default is 1000.

1. Type a number from 100 to 100,000.
2. Choose **Apply**, or press Enter.

Under the field: "From 100 to 100,000, newest first. Open repositories reload."
Any other value shows "Enter a whole number from 100 to 100,000." and is not saved.

### Merging

The checkbox is **Fast-forward merges when possible**.
It is off by default.

Under it: "Off: a merge always makes a merge commit, so the merged branch stays visible in the
history. On: when the current branch has nothing of its own, it just moves forward."

See [Merging](merging.md).

### Default pull

This is the pull that the toolbar's **Pull** button runs.
Choose one of:

- **Pull (fast-forward if possible)**, the default;
- **Pull (fast-forward only)**;
- **Pull (rebase)**.

The **Pull options** menu next to **Pull** marks the chosen one with "(default)".
See [Sync](sync.md).

### Conflicts

The checkbox is **Resolve conflicts automatically**.
It is on by default.
It stays disabled until the saved value has been read.

Under it: "When a merge, rebase, cherry-pick, revert or pull you start here stops with conflicts,
each file whose two sides changed different functions, classes or keys is merged again and
written, in the languages it knows, where that is safe. Nothing is accepted until you press Accept
or Accept all."

See [Automatic conflict resolution](auto-resolve.md).

## Appearance

The **Theme** is **Light**, **Dark** or **System**.
The default is **System**, which "follows the system’s appearance."

## GitHub

This section shows your GitHub **Account** and your **SSH key**.
See [GitHub](github.md).

## Git flow

This section holds the git flow branches and prefixes of the active repository.
See [Git flow](git-flow.md).

## Where settings are kept

GitPerseus keeps your settings, open tabs, recent repositories and each repository's priority branches
in one file:

`~/Library/Application Support/com.gitperseus.app/settings.json`

This is your own data file.
GitPerseus rewrites it as you change settings, open or close tabs, or change priority branches.
For the priority branches, see [Priority branches](branches.md#priority-branches).

If that file cannot be read as settings, GitPerseus renames it `settings.json.bad` in the same folder,
starts with the defaults, and keeps the renamed file for you.
A commit limit or auto fetch interval outside its range is brought into range.
A theme, default pull or fast-forward choice GitPerseus does not recognize is replaced by its default, priority branch entries it cannot use are dropped, and the rest of the file is kept.
If the list of open tabs or recent repositories, or the active tab's number, is not of the right kind, GitPerseus sets the whole file aside as `settings.json.bad` and starts with the defaults.

If the file cannot be read for another reason, you see "Settings could not be read, so this run uses
the defaults and saves nothing. Your settings file is unchanged."

If a change cannot be saved, you see "Your open tabs and recent repositories could not be saved.
GitPerseus keeps them for this run and tries again the next time a tab opens or closes or a setting
changes."

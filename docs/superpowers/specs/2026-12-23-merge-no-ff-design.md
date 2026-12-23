# A merge makes a merge commit by default

The owner, 2026-12-23, after merging a branch in the window and seeing it fast-forward: "I want fast forward to be disabled by default."

## What changes

Every merge the app runs makes a merge commit, also when the current branch has nothing of its own and Git could simply move it forward. A person who prefers the old behaviour turns it back on in Settings.

- A new app setting, `merge_fast_forward`, a boolean, **off by default**. A settings file written before this change has no such field and reads as off.
- Off: the merge runs `git merge --no-ff --no-edit --end-of-options <rev>`.
- On: the merge runs `git merge --ff --no-edit --end-of-options <rev>`.
- The app's setting decides, and it says so to Git explicitly in both positions. The repository's or the person's `merge.ff` is no longer read for a merge the app runs. So the window, the preview and the result cannot disagree, whatever a config file says.
- It covers every way the app starts a merge: the menu's merge entries, a drop on a branch (also the two-step entries that switch first, and "merge the current branch into the target"), and the palette.
- It does not cover Pull (which keeps "as your Git settings say"), continuing a stopped merge, or anything that is not a merge.
- Merging something the current branch already contains still changes nothing and is reported as done.

## What a person sees

- Settings gains one checkbox, `Fast-forward merges when possible`, with the help line `Off: a merge always makes a merge commit, so the merged branch stays visible in the history. On: when the current branch has nothing of its own, it just moves forward.`
- The command preview of a merge shows the flag that will be used.
- The ghost preview on the graph (what the merge would do) follows the setting: with it off, a merge that could fast-forward is shown as a merge commit.
- Undo of a merge is unchanged: it puts the branch back where it was.

## Decided without the owner

- The setting is the app's, for every repository, next to the theme and the commit limit. Cost: a repository that wants the other behaviour cannot have it alone.
- The app's setting overrides `merge.ff`, including `merge.ff = only`. Cost: a person who relies on `only` to refuse real merges loses that refusal inside the app.
- No per-merge choice in the menus. Cost: changing it for one merge means a trip to Settings.

## Anti-goal

A merge whose preview says one thing and whose result is the other.

# Interactive rebase

The owner, 2026-12-24, asked whether the app has rebase and conflict resolution, was told what is missing (interactive rebase: reorder, squash, reword, drop; a three-pane merge view; picking a side per conflict block; an external merge tool) and answered "do it". This document is the first of two; the other is `2026-12-24-conflict-resolution-design.md`.

## Today

`Rebase` replays the current branch onto another branch, remote branch or tag (`git rebase <onto>`), as one step that can be undone. A stop on a conflict shows the conflict banner with `Continue`, `Skip` and `Abort`. The commits themselves cannot be reordered, joined, reworded or dropped.

## What the person does

Two ways in, both opening the same dialog:

- On a commit of the current branch, in the graph's menu: `Rebase interactively from here…`. The dialog holds that commit and every commit after it up to the current branch's tip.
- On a branch, remote branch or tag: `Rebase interactively onto NAME…`. The dialog holds the current branch's commits that NAME lacks, and they are replayed on NAME.

Both are in the palette too (`rebase.interactive` picks a commit of the current branch; `ref.rebaseInteractive` picks a reference).

```
Rebase 4 commits of feature/login                         onto a1b2c3d
┌──────────────────────────────────────────────────────────────────┐
│ ⠿ [Pick   ▾]  9f3e2a1  Fix the typo in the login error            │
│ ⠿ [Squash ▾]  77c0d4e  wip                                        │
│ ⠿ [Reword ▾]  41aa9b0  Add login form            [edit message…]  │
│ ⠿ [Drop   ▾]  c2d81f3  debug printing                             │
└──────────────────────────────────────────────────────────────────┘
2 of these commits are already on origin/feature/login. Rewriting them means a force push.

Result: 2 commits.                              [Cancel]  [Rebase]
```

- The newest commit is at the top, as in the graph. A line can be dragged by its handle, or moved with Alt+Up / Alt+Down.
- Each line has one action: `Pick` (keep), `Reword` (keep, with a new message), `Squash` (join into the commit below, keeping both messages), `Fixup` (join into the commit below, keeping only that one's message), `Drop` (leave out). The oldest line cannot be `Squash` or `Fixup`: there is nothing below it. Nor can a line with only dropped lines below it: `Rebase` is disabled with `Commit X has nothing below it to join into.`
- `Reword` opens the message in a field under the line. A line that others are squashed into shows the joined message in the same kind of field, prefilled the way Git joins them, and it can be edited.
- A field left as it was sends nothing: a `Reword` whose text was not changed is a `Pick`, and a joined message that was not changed is joined by the core from the commits' stored messages, the way the field showed it (each without its leading blank lines and trailing white space, a blank line between two).
- Git keeps no leading blank line in a message that lines are joined into (a joined message, or a reword with a `Fixup` after it). Such a field never shows leading blank lines, after any typing and after any change of action or order, so what it shows is what Git stores. A lone `Reword` keeps them. What a field shows is what is sent, always: one function decides a message's bytes, and both the field and what `Rebase` sends come from it.
- A commit whose stored message is not valid UTF-8, or that carries an `encoding` header other than UTF-8, can be picked, moved and dropped, and can be a `Fixup` (its message is discarded); it cannot be reworded, cannot be a `Squash`, and nothing can be squashed into it. Those actions are disabled on it with the reason `This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.`, and the core refuses the same with the same sentence. Where such a commit will be replayed the line shows the note `Git saves this message as UTF-8 when it rewrites the commit.` (Git saves any message it rewrites as UTF-8: invalid bytes read as Latin-1, a named encoding converted.) So the app never hands Git raw bytes that are not UTF-8 as a message: when such a commit stops on a conflict and is continued, the message the app hands Git is the one Git itself would save. At a stop where the person typed nothing, the app sends no message of its own: at a `pick` it hands Git the commit's message as Git saves it, at a `fixup` the target's message as Git itself prepared it (`message-fixup`), so a target Git kept unchanged is not stored garbled.
- A dropped line is shown struck through and stays in the list until the dialog closes.
- `Result: N commits.` counts what will exist afterwards. `Rebase` is disabled until something differs from the starting list (for `…onto NAME…` it is enabled at once: replaying on NAME is already a change). When every line is `Drop`, `Rebase` is disabled and the line reads `Nothing would be left.`
- The warning line appears when any listed commit is reachable from the branch's upstream or from any remote-tracking branch; it names the first such branch.
- After `Rebase` the dialog stays open, the button reading `Rebasing…`, until the core has answered. While `Rebasing…` shows, the dialog is locked: no line can be moved, no action changed, no field edited; `Cancel` is disabled and Escape and a click outside do nothing. It never says the rebase is cancelled when it is not. What closes it is the core's answer only: a rebase that ran (done, or stopped on a conflict) closes it; a refusal is shown in the dialog and unlocks it, with the order, the actions and the typed messages as they were sent, and the focus back on `Rebase`. The lock belongs to the dialog's plan, not to each control: a locked plan ignores every change, whatever the event (a drag already in progress when `Rebase` is pressed ends without moving anything).
- Keys: Up / Down move the focus, `p` `r` `s` `f` `d` set the action of the focused line when no text field has the focus, Enter in the list does nothing destructive, Escape cancels (asking `Discard the messages you typed?` first only when a message was typed).

## What happens

- One step: `Rebase N commits of BRANCH interactively` (`1 commit` for one). Undo puts the branch back where it was, exactly as the existing `Rebase` step's undo does, with the same conditions.
- No editor window ever opens. The order, the actions and the messages are handed to Git by the app; the messages reach Git as the bytes the person typed.
- A conflict stops the rebase as today. The conflict banner then also says how far it is: `Rebasing: commit 3 of 7.` `Continue`, `Skip` and `Abort` work as today; `Abort` puts everything back. The count is the dialog's lines from the oldest, each line once: a dropped line and a line joined into another count as one each, so a stop inside a squashed group names the joined line's own place.
- `Skip` of a commit that others are joined into drops them with it (Git would join them into the commit before it, which the dialog did not show). Its confirmation then says so: `Skipping this commit also drops the commits squashed into it.` A failed `Skip` leaves Git's todo list as it was.
- A stop that the person resolves to no change and then continues: Git makes no commit there. The Skip rule holds: the commits squashed into it are dropped with it, and when there are any, `Continue` asks first: `Nothing is left of this commit. Continuing drops it and the commits squashed into it.` It asks only when nothing is staged and no tracked file has a change in the working tree; with unstaged changes to tracked files (Git refuses to continue over them) `Continue` runs nothing and says `Stage your changes or discard them, then continue.`
- When a step stops, Git names the commit it could not apply with its subject. Subjects and messages are hidden in what the app logs and shows of that run, on stdout and stderr alike; the stop is told in the app's own words. A line passes into the log and the error's detail only when the whole line matches one of Git's forms whose variable parts are nothing but a path, a number or an abbreviated object id (progress `Rebasing (n/m)`, `Auto-merging <path>`, `CONFLICT (content|add/add|submodule): Merge conflict in <path>`, the lists of paths in the way, Git's fixed errors and advice); a path is the only free text that passes. Every other line becomes fixed words that carry what can be said safely: a summary or a `could not apply` line keeps the commit's id and says `(message not shown)`; any other `CONFLICT` line (modify/delete, rename/delete, file/directory, rename/rename and the rest, which name the commit as `<id> (<subject>)`) is `CONFLICT (<kind>)` with the kind taken from a closed list of Git's kinds; Git's `Successfully rebased and updated …` is `Git finished the rebase.`; anything else is `(a line of Git's output that may hold a message: not shown)`. A `\r` ends a piece of a line: after one only a form with no free text passes whole, and after a piece that does not pass the rest of the line goes. The first fragment after the note where kept output was cut is dropped. This holds whatever bytes the subject holds (a carriage return, a tab, other control characters, invalid UTF-8, words shaped exactly like one of Git's lines). A stop with a conflict is the conflict banner. A failed run the app steers says what the core sees afterwards: with a rebase in progress and conflicted files, `Git could not apply a commit. The rebase is still in progress: continue or abort it.`; with a rebase in progress and no conflicted file (unstaged changes at Continue, an untracked file in the way, a failing hook, a signing failure), `Git stopped the rebase. It is still in progress: continue or abort it.`; otherwise `Git could not carry out the rebase.` Git's own text, so filtered, is the error's detail and the operation log entry.
- A commit that becomes empty when it is replayed (its change is already on the new base) stays, as an empty commit, so the result has the commits `Result: N commits.` said and the lines joined into it join it as shown.
- Refused in the app's own words, with nothing run:
  - not on a branch (detached HEAD): `HEAD is not on a branch. Switch to a branch to rebase its commits interactively.` (also why the menu entries are disabled then);
  - the commit is not on the current branch: `That commit is not on the current branch.`;
  - the range holds a merge commit: `These commits include a merge. memegit does not rebase merges interactively.`;
  - the range is longer than 200 commits: `That is more than 200 commits. memegit rebases up to 200 interactively.`;
  - another operation is in progress: `A rebase is in progress. Continue or abort it first.` (or merge, cherry-pick, revert);
  - the branch has no commits yet: `The current branch has no commits yet: there is nothing to rebase.`;
  - onto a reference that already has every commit of the branch: `BRANCH has no commits that NAME lacks: there is nothing to rebase.`;
  - the working folder has uncommitted changes: `Commit or stash your changes first.` (untracked files do not count: Git replays over them, as it does today);
  - an empty message after `Reword`, or an empty joined message: `A reworded or squashed commit needs a message.`
- The list is a snapshot. If the branch, its tip or any listed commit is no longer what the dialog showed when `Rebase` is pressed, nothing runs: `The branch changed since you opened this. Open it again.`

## Rules

- The project's security rules hold. What the interface sends (the commit ids, their order, the actions, the messages, the target) is untrusted: every id must be one the core's own fresh look lists, each exactly once; actions are a closed set; a message never passes through a shell and never appears in a command line, a log line, a title or an error; revisions go to Git after `--end-of-options` as today.
- Whatever the app writes to steer Git (the todo list, the messages) lives inside the repository's Git folder, is readable by the person only, and is removed when the rebase ends, however it ends. When the app was killed during a run (Git carries on without it), the folder is removed when the repository is next opened and no rebase is in progress, or else at the first status read that finds none in progress; never while a rebase that needs it is in progress.
- The command Git is told to run as its editor contains nothing from the repository or from the person: no branch name, no message, no path that was not built by the app and quoted.
- The person's own Git settings that change a rebase (`rebase.autoSquash`, `rebase.autoStash`, `rebase.updateRefs`, `rebase.rebaseMerges`, `commit.gpgSign`, hooks) are honoured where they do not make the result differ from what the dialog showed; where one would, the app's run overrides it for that run and the design's smoke list says which. Hooks run as Git runs them: a `prepare-commit-msg` or `commit-msg` hook the person installed may still change a message, as it would on the command line.
- Speed: nothing new on a pointer move or on a graph frame; on opening a repository, one check that no folder was left by a killed run (at launch that is one such check for each restored tab, accepted). The dialog's list is read on demand, in-process, bounded by the 200 limit: the walk from the branch's tip stops at 201 commits. Only when it stops there without meeting the commit the dialog starts from is that commit looked for further, over the branch's commits dated no earlier than a day before it, to tell "more than 200" from "not on the current branch". A drag measures the lines once, when it starts.

## Decided without the owner

- Five actions; no `edit` (stop to amend), no `exec`, no `break`. Cost: amending a commit in the middle still needs the command line.
- Merges in the range are refused, not flattened. Cost: a branch with a merge in it cannot be tidied here.
- Uncommitted changes are refused, not stashed for the person. Cost: one more step for them.
- Newest on top, matching the graph, though Git's own list is oldest first. Cost: `Squash` joins "into the commit below", which a Git expert may expect to read "above".
- 200 commits at most. Cost: longer ranges need the command line.

## Every sentence

What the dialog, its ways in and the core can show, word for word (`N`, `BRANCH`, `NAME`, `X` and `ID` stand for what is filled in):

- Title and header: `Rebase N commits of BRANCH` (`1 commit`), then `onto X` (the base's short id), `onto NAME` or `from the first commit`. While the list is read: `Reading the commits…`.
- Menus: `Rebase interactively from here…` (its tip: `Reorders, rewords, squashes or drops this commit and every later one of BRANCH`), `Rebase interactively onto NAME…`. Palette: `Rebase BRANCH interactively from…` (step: `Rebase BRANCH interactively from: choose a commit`), `Rebase BRANCH interactively onto…` (step: `Rebase BRANCH interactively onto: choose a branch`).
- Lines: the handle's tip `Drag to move`; fields `New message for X` and `Joined message for X`; an action disabled on a commit whose message is not stored as UTF-8: `This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.`; the note `Git saves this message as UTF-8 when it rewrites the commit.`
- Below the list: the warning line (`N of these commits are already on NAME. Rewriting them means a force push.`, or `1 of these commits is already on NAME. Rewriting it means a force push.`), `Result: N commits.` (`1 commit`), `Nothing would be left.`, `Commit or stash your changes first.`
- Why `Rebase` is disabled: `Nothing would change: choose an action or move a line first.`, `Commit X has nothing below it to join into.`, `A reworded or squashed commit needs a message.`, `Nothing would be left.`, `Commit or stash your changes first.`, `This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.`, or, while another change is running, the app-wide `Wait for “X” to finish`; while it runs: `Rebasing…`.
- Escape with a typed message: `Discard the messages you typed?`, `The rebase is cancelled and the messages you typed are lost.`, `Discard`.
- The banner: `Rebasing: commit N of M.`; Skip's confirmation adds `Skipping this commit also drops the commits squashed into it.` when it applies; Continue asks `Nothing is left of this commit. Continuing drops it and the commits squashed into it.` when it applies.
- Errors of a run the app steers: `Git could not apply a commit. The rebase is still in progress: continue or abort it.`, `Git stopped the rebase. It is still in progress: continue or abort it.`, `Git could not carry out the rebase.`; Continue over unstaged changes: `Stage your changes or discard them, then continue.`
- The core's refusals: those listed under "What happens", and `The branch changed since you opened this. Open it again.`, `There is no commit ID in this repository.`, `"NAME" does not point at a commit.`
- The core's failures: `The rebase plan is not valid.` (a plan the dialog never sends), `Could not prepare the rebase in the repository's Git folder.`, `memegit cannot rebase interactively in a repository whose path is not text.`, `Could not read HEAD.`, `Could not read the branch's commits.`, `Could not read a commit.`

## Anti-goals

A rebase whose result differs from what the dialog showed. A message changed by a byte on its way to Git. An editor window from Git. A half-finished rebase the banner cannot continue or abort.

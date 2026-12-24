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
- A dropped line is shown struck through and stays in the list until the dialog closes.
- `Result: N commits.` counts what will exist afterwards. `Rebase` is disabled until something differs from the starting list (for `…onto NAME…` it is enabled at once: replaying on NAME is already a change). When every line is `Drop`, `Rebase` is disabled and the line reads `Nothing would be left.`
- The warning line appears when any listed commit is reachable from the branch's upstream or from any remote-tracking branch; it names the first such branch.
- Keys: Up / Down move the focus, `p` `r` `s` `f` `d` set the action of the focused line when no text field has the focus, Enter in the list does nothing destructive, Escape cancels (asking first when a message was edited).

## What happens

- One step: `Rebase N commits of BRANCH interactively` (`1 commit` for one). Undo puts the branch back where it was, exactly as the existing `Rebase` step's undo does, with the same conditions.
- No editor window ever opens. The order, the actions and the messages are handed to Git by the app; the messages reach Git as the bytes the person typed.
- A conflict stops the rebase as today. The conflict banner then also says how far it is: `Rebasing: commit 3 of 7.` `Continue`, `Skip` and `Abort` work as today; `Abort` puts everything back.
- Refused in the app's own words, with nothing run:
  - not on a branch (detached HEAD);
  - the commit is not on the current branch;
  - the range holds a merge commit: `These commits include a merge. memegit does not rebase merges interactively.`;
  - the range is longer than 200 commits: `That is N commits. memegit rebases up to 200 interactively.`;
  - another operation is in progress;
  - the working folder has uncommitted changes: `Commit or stash your changes first.` (untracked files do not count: Git replays over them, as it does today);
  - an empty message after `Reword`, or an empty joined message: `A reworded or squashed commit needs a message.`
- The list is a snapshot. If the branch's tip or any listed commit is no longer what the dialog showed when `Rebase` is pressed, nothing runs: `The branch changed since you opened this. Open it again.`

## Rules

- The project's security rules hold. What the interface sends (the commit ids, their order, the actions, the messages, the target) is untrusted: every id must be one the core's own fresh look lists, each exactly once; actions are a closed set; a message never passes through a shell and never appears in a command line, a log line, a title or an error; revisions go to Git after `--end-of-options` as today.
- Whatever the app writes to steer Git (the todo list, the messages) lives inside the repository's Git folder, is readable by the person only, and is removed when the rebase ends, however it ends.
- The command Git is told to run as its editor contains nothing from the repository or from the person: no branch name, no message, no path that was not built by the app and quoted.
- The person's own Git settings that change a rebase (`rebase.autoSquash`, `rebase.autoStash`, `rebase.updateRefs`, `commit.gpgSign`, hooks) are honoured where they do not make the result differ from what the dialog showed; where one would, the app's run overrides it for that run and the design's smoke list says which. Hooks run as Git runs them: a `prepare-commit-msg` or `commit-msg` hook the person installed may still change a message, as it would on the command line.
- Speed: nothing new on launch, on a pointer move or on a graph frame. The dialog's list is read on demand, in-process, bounded by the 200 limit.

## Decided without the owner

- Five actions; no `edit` (stop to amend), no `exec`, no `break`. Cost: amending a commit in the middle still needs the command line.
- Merges in the range are refused, not flattened. Cost: a branch with a merge in it cannot be tidied here.
- Uncommitted changes are refused, not stashed for the person. Cost: one more step for them.
- Newest on top, matching the graph, though Git's own list is oldest first. Cost: `Squash` joins "into the commit below", which a Git expert may expect to read "above".
- 200 commits at most. Cost: longer ranges need the command line.

## Anti-goals

A rebase whose result differs from what the dialog showed. A message changed by a byte on its way to Git. An editor window from Git. A half-finished rebase the banner cannot continue or abort.

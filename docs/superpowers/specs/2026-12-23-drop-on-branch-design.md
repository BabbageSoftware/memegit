# Dropping a branch, a tag or a commit on another branch

## Intent

The owner: "dragging branch/tag name to another must open context menu to allow actions like
merge". Today a drag has one place to land: the working row, which stands for the current branch.
A branch dropped on another branch's name does nothing.

This lifts a non-goal of the working row's design
(`2026-12-22-working-row-and-ghost-design.md`: "Dropping onto anything but the working row"), on
the terms that design named: an action on another branch needs a switch first, and says so.

## Goals

1. A branch, a tag or a commit dropped on a local branch's name opens a menu of what the two can
   do together. A drop never runs anything; the menu's entry does.
2. The name under the pointer shows that it will take the drop.
3. Nothing new in the core: every entry is made of writes that exist, each a step with its own
   receipt and its own undo.

## Non-goals

- Targets other than a local branch: a remote branch, a tag, a commit row, a stash. (A push to a
  named remote branch, moving a tag or resetting another branch need writes the core does not
  have.)
- Fast-forwarding or moving a branch without switching to it.
- A preview (ghost) for a branch that is not checked out: the forecast measures against HEAD.
- Dropping on a label hidden behind `+N`, or on the hover card. The left panel lists every branch.

## Anti-goals

- An entry that switches branch without saying so in its words.
- A drop that runs something.
- A reset of a branch reached through a switch: too easy to do by accident.

## What the person sees

- **Where a drop lands.** The working row, as before; and a local branch's name: its pill in the
  graph's branch column, or its line under `LOCAL` in the left panel. The branch being dragged is
  not its own target. With a detached HEAD only the working row stands for "where you are".
- **While dragging.** Over a name that takes the drop, the name is marked: in the graph an accent
  ring around the pill; in the left panel the accent outline and the selection tint on the line.
  The chip shows `dragged → target`. Over the current branch's name the preview shows exactly as
  over the working row.
- **What can be dragged.** As before, and now also the current branch's own name (its pill and its
  line): it has nothing to do with the working row, but it can be dropped on another branch.
- **The menu on the current branch's name** is the working row's menu, unchanged, with its
  preview.
- **The menu on another local branch `B`**, named `dragged and B`:
  - a branch or tag `A`: `Switch to B, then merge A into it`; `Switch to B, then rebase it onto A`;
  - a commit `abc1234`: `Switch to B, then cherry-pick abc1234`; `Switch to B, then revert abc1234`.
  Each entry's title: `Two steps: the switch and the action. Each can be undone on its own.` An
  entry is disabled for the reasons its second half has today (a merge commit cannot be
  cherry-picked or reverted; another write is running). No reset entries.
- **Choosing an entry** switches to `B`. If the switch is refused (uncommitted changes in the
  way), the usual notice says so and nothing else happens. If it succeeds, the second step runs
  as it would from the working row; a conflict is handled as any conflict, on `B`. Two receipts,
  two entries in the timeline.

## How it works

- The drag's store knows targets by identity, not as one rectangle: the working row, or a local
  branch by name (with whether it is the current one). Each surface that shows names answers "what
  is at this point": the working row, the graph (the layout that draws the pills), the left panel
  (arithmetic over its lines). The test runs on pointer moves during a drag only.
- The pair's entries take the target: for the current branch they are today's; for another branch
  they are built from the same reference and commit entries, each run after `branch_switch`.
- The graph draws the ring from one more input to its frame, checked only on the row that holds
  the target; the left panel marks its line from the drag's state.

## Approaches

1. **Two existing steps in sequence, chosen from a menu that names both** (chosen). No core work,
   every piece already undoable, and the switch is visible in the words, the receipts and the
   timeline.
2. One new core step "switch and merge" with its own undo. One receipt, one undo; but merge's undo
   refuses a changed HEAD today, so it needs a new step kind, record and planner for each action.
3. Acting without a checkout (fast-forward by moving the ref; merge in a temporary worktree).
   Fast and leaves the working tree alone; new writes with new failure modes, and conflicts would
   have nowhere to be resolved.

## Constraints

- Hit tests run only while a button is down in a drag; no listener is added outside a drag.
- The graph's frame gains no per-row work: the ring is drawn for at most one row.
- The words of the working row's menu and of every existing action do not change.

## Left to the builder

How the surfaces register with the drag's store; the ring's exact geometry; how the left panel
maps a point to a line.

## Decided without the owner

- Only local branches take a drop; tags and remote branches do not.
- Merge into another branch is "switch, then merge": two steps and two undos, not one.
- No preview for a branch that is not checked out.
- No reset behind a switch.
- The current branch's name can now be dragged.

## Asked by the owner after using it: merging the current branch into the target

The owner's words: "drag drop context menu when it goes from branch to branch we must have
option to merge current branch into target". Asked which was meant, the owner chose: an extra
entry that merges the branch you are on into the target, whatever branch was dragged.

- **The entry.** In the menu of a branch or tag dropped on another local branch `B`, after the two
  entries for the dragged thing: `Switch to B, then merge C into it`, where `C` is the current
  branch. Same title, same two steps, same undo as the other entries.
- **When it is absent.** HEAD is detached or unborn (there is no current branch to name); the
  dragged thing is the current branch itself (the first entry already says exactly this); the
  target is the current branch (that is the working row's menu).
- A commit dropped on a branch does not get it: the owner asked for branch to branch.

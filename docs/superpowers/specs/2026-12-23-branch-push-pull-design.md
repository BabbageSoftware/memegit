# Push and pull on each branch

The owner, 2026-12-23: "add push/pull to each branch".

## Today

Push and Pull exist only in the toolbar and act on the branch that is checked out. To push another branch a person must switch to it first.

## What changes

Every local branch gets `Push NAME` and `Pull NAME`: in the branch line's menu (the `⋯` button and a right-click, in the left panel and on a graph label), and in the palette's branch actions. The current branch has them too; there they do exactly what the toolbar's buttons do.

### Push NAME

- Goes where the toolbar's Push would send that branch if it were checked out, by the same one rule: to the active remote; to the branch's upstream when that upstream is on the active remote, otherwise to the branch of the same name; the upstream is set only when the branch has none configured.
- Works for a branch that is not checked out: nothing in the working tree is touched and HEAD does not move.
- A refused push (the remote has commits the branch lacks) offers `Force push…` exactly as today, for that branch, with the same lease and the same confirmation; the confirmation names the branch and its destination and goes only where it was confirmed.
- It is the same kind of step as today's Push, titled `Push NAME`, with the same effect on Undo (what was published stays published).

### Pull NAME

- On the current branch: today's Pull, unchanged.
- On another branch: a fast-forward only. The branch on the remote is fetched and the local branch moves forward to it, without a checkout. When the two have diverged, or the local branch has commits the remote lacks, nothing moves and the person is told: `NAME cannot be pulled without switching to it: it and REMOTE/BRANCH have each got commits the other lacks. Switch to NAME, then pull.` (when only the local side is ahead: `NAME is already ahead of REMOTE/BRANCH: there is nothing to pull.`).
- Where it pulls from follows the same rule as Push's destination: the branch's upstream when it is on the active remote, otherwise the branch of the same name on the active remote.
- A branch checked out in another worktree is not moved from here. Git refuses it; the failure is shown like any other. (The worktrees design disables the entry with a reason once the app knows worktrees.)
- It is a step, titled `Pull NAME`. Its undo puts the branch back where it was (only if the branch is still where the pull left it); what was fetched stays.

### What the person is told before it runs

- Each entry's tip and command preview name the remote and the branch that will be used, by the same data and rule as the toolbar's: `Push NAME to REMOTE/BRANCH`, `Push NAME to REMOTE and make the remote branch its upstream`, `Pull BRANCH from REMOTE into NAME (fast-forward only)`.
- With no remote: disabled, `Add a remote first`. While a write runs: disabled with the usual reason.
- The `↑n ↓n` counts on a branch line stay what they are today (against the branch's configured upstream). When that upstream is not on the active remote the counts and the entries can speak of different remotes; the entries' tips say where they go.

## Rules

- One decision: where a branch is pushed and pulled is decided by the core's existing rule for the active remote and the upstream, taking the branch as a parameter. The toolbar is the case "the current branch". No second way of deciding in Rust or TypeScript.
- A branch's name reaches Git only as a full reference name (`refs/heads/NAME`) after the core has found that reference; after `--`.
- The security rules of the active remote hold unchanged (a remote's name only when `git remote` lists it; upstream settings are untrusted and only validated values are used).
- No new work on the graph's frame or on pointer moves.

## Decided without the owner

- Entries in menus and the palette, no buttons drawn on every branch line. Cost: two presses instead of one.
- Pull of a branch that is not checked out is fast-forward only. Cost: a diverged branch needs a switch.
- No entries on remote-branch lines. Cost: none known.

## Anti-goals

A push or pull that goes somewhere the entry did not name. A pull that changes files in the working tree of a branch the person is not on.

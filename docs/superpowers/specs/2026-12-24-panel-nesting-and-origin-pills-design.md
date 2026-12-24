# The left panel nests, the working row steps aside, and the graph shows where the remote is

Date: 2026-12-24. Status: approved by the owner on 2026-12-24; plan: `docs/superpowers/plans/2026-12-24-panel-nesting-and-origin-pills.md`.

## Why

The owner's five requests, in their words:

1. "in remote panel on the left, remote branches should be nested below"
2. "worktree name must be visible, instead of 'main worktree' tag use icon instead, highlight current worktree instead of 'here' tag"
3. "branches should be groupped in a 'folder' like structure that share the same 'folder' name. for example: features/x, and features/y should be nested in 'features' folder"
4. "'working changes' should not be visible if there are no working changes"
5. "in git tree, show where origin branch is. atm we don't know where origin branch is, but git reports local is 52 ahead. remote branch is distinct with icon. local branch in git should have remote icon only when local and remote are on the same commit"

What they have in common (my reading): the panel and the graph should show what is true and useful now, and nothing else. A worktree whose name is cut to `m.` by two tags, a row that says `No changes`, a flat list of forty `features/…` branches, and a local pill that carries a server's icon while it is 52 commits ahead of that server all fail that.

## What the owner decided

- Item 4: the working row hides only while the repository is fully idle. It comes back for an operation in progress and while something is dragged. `Amend last commit…` is reachable from the newest commit's menu and the palette (it is in the palette already; see Part 4).
- Item 5: when a local branch and its remote branch are on the same commit, the graph shows one folded pill, not two.
- Items 1 and 3: folders apply to local branches and to each remote's branches. Tags stay flat.

Everything else below is my call, marked "(call)" where it is a choice the owner may want to change.

## Goals

- A remote's branches read as belonging to it: indented, without the remote's name in front, under a line that folds.
- A worktree's name is always readable. Which one is the main one and which one this window shows are still plain at a glance.
- Branches that share a prefix fold away together.
- The graph has no `Working changes` row while there is nothing to say about the working tree, and nothing the row was the door to is lost.
- In the graph a remote branch is recognisable as one, and a local branch says "this is what the server has" only when that is true.

## Not goals

- No change to the core, to what a reference read returns, or to which commits a scope walks. A remote branch that is outside the scope being shown (for example one that is ahead of the current branch, under the current-branch scope) is still not in the graph.
- No folders for tags or stashes.
- No "spring open" of a folded folder when a drag hovers over it.
- No new way to count ahead and behind.

## Anti-goals

- Slower. The panel's lines are still worked out once per change of the references, the filter or a fold, never per line drawn, and only the lines in view are in the document. The graph still allocates nothing per frame and compares a few numbers per pointer move.
- A layout that jumps while the person is pointing at something: no row may appear or disappear under an open menu or because of a hover.
- A line whose click target, drop target or keyboard position differs from where it is drawn. The panel's drop hit test and the graph's pill hit test keep using the same layout the drawing uses.
- Any reference name, path or address shown other than as plain text.

## Constraints

- Interface only (TypeScript, React, the canvas). `src/ipc/bindings.ts` is not touched.
- Colours from existing tokens only. Icons drawn for this app, except the three server marks already in `src/features/icons/hostPaths.ts`.
- Every new control has a name for a screen reader, is reachable by keyboard, and keeps 4.5:1 text contrast on the current line's tint.
- The exact words below are used verbatim.

## Approaches

**How to build it.** One way fits: interface only. Everything the five items need is already in what the interface holds: each local branch's commit, its upstream's name, each remote branch's commit, each remote's address, the worktrees' flags, the status. A core change would add a round trip and a bindings change for facts the interface can already compare. Rejected: asking the core for a ready-made tree of folders (the fold state and the filter live in the interface, so the tree would be rebuilt there anyway); asking the core to drop folded remote labels from graph rows (the graph rows are streamed and cached; the fold depends on the references, which change without the rows changing).

**Item 4, how `Amend` is reached when the row is hidden.** Three were put to the owner: (A) hide the row only while fully idle, with `Amend last commit…` on the newest commit's menu and the palette; (B) hide it whenever the tree is clean, amend from the commit menu only, no drop target; (C) keep the row and only shrink it. The owner picked A: nothing the row was the door to is lost, and the row is gone in the common case.

**Item 5, same commit.** Two were put to the owner: one folded pill (the local name, then the server's icon), or two pills side by side. The owner picked the folded pill: two pills saying the same thing on one row are the noise this work removes.

**Items 1 and 3, where folders apply.** Local only, or local and each remote's branches. The owner picked both.

## Part 1. Remote branches nest under their remote

```
▾ REMOTE                       + 1
  ▾ [gh] origin        active   3
        main
      ▾ features                2
           login
           search
     upstream-old/main               a branch of no configured remote: flat, full name, last
```

- A remote's line gains a fold arrow at its start and, at its end, the number of its branches (after `active` when it is the active remote). `no branches yet` stays for a remote with none; such a line has no arrow and no number.
- Clicking the arrow, or pressing Left / Right with the line focused, folds and opens it. The line's menu and double-click are as today.
- A branch under its remote shows its name without the remote's name and the slash: `main`, not `origin/main`. Its tip, its menu's label and everything handed to actions keep the full name.
- A remote's branches follow the folder rules of Part 3.
- A branch of no configured remote is as today: after the last remote, flat, full name.

## Part 2. Worktrees

```
▾ WORKTREES                    + 2
  [home] memegit       main                 ← this window's worktree: highlighted
  [tree] ir            sdd/interactive-rebase   locked
```

- The `main worktree` chip goes. The main worktree's line starts with a "home" icon (a new icon, drawn for the app); a linked worktree's line starts with the existing worktree icon. For a screen reader the main one's name ends `, main worktree`. Its tip is unchanged (the path, then `The main worktree cannot be removed.`).
- The `here` chip goes. The worktree this window shows is highlighted exactly as the current branch is under LOCAL (the accent tint and the 2 px accent bar), carries `aria-current="true"`, and for a screen reader its name ends `, shown in this window`.
- `locked` and `missing` stay as chips: they are rare and matter. (call)
- The name gets the room first: when the line is too narrow the branch's name is cut before the worktree's name is. (call)

## Part 3. Folders

```
▾ LOCAL                          7
  1  main                    ✓        priority branches: first, flat, numbered, full name
  ▾ features                 2        a folder: arrow, name, how many branches it holds
       login               ↑2
       search
  ▾ release                  2
       2026/q1                        a level that only one branch continues stays joined
       hotfix
     hotfix-1
     sdd/mem-probe                    one branch alone under a prefix: no folder
```

Rules, the same under LOCAL and under each remote:

1. **When a folder exists.** Take the branches of the list (under LOCAL: those that are not priority branches; under a remote: its branches, by their name without the remote's). A folder exists for a prefix (the text before a `/`) when two or more of them start with it followed by `/`. A branch that is alone under its prefix is a plain line with its full name.
2. **Deeper levels.** Inside a folder the rule applies again to what follows the folder's prefix. So `release/2026/q1` and `release/2026/q2` give `release` ▸ `2026` ▸ `q1`, `q2`; `release/2026/q1` and `release/hotfix` give `release` ▸ `2026/q1`, `hotfix`. (The sketch above first showed `2026/q1` and `2026/q2` joined under `release`, against this rule; corrected on 2026-12-24 while building: the rule stands, two branches under `release/2026` make a `2026` folder.)
3. **Order.** By name, as today, a folder standing where its name sorts among the lines beside it. (call)
4. **A branch's line inside a folder** shows the part of its name after the folder's prefix. Its tip starts with the full name (then what the tip says today). Its menu's label, drag, drop and every action use the full name.
5. **A folder's line:** a fold arrow, the folder's name, and at the end how many branches it holds at any depth. It is a button named `NAME, folder, N branches`, with `aria-expanded`. Click, Enter, Space, Left and Right fold and open it. It has no menu and no double-click, is not dragged, and takes no drop.
6. **Indent.** One step (12 px) per level, added to the section's indent.
7. **Fold state.** Folders start open. A fold is remembered for the repository by section, remote and full prefix, for as long as the app runs, and across restarts if the panel's section folds already are (the builder finds out; whatever the sections do, folders do). A remembered fold whose folder no longer exists is forgotten.
8. **The current branch in a folded folder.** The one line that stands for it, the outermost folded folder that holds it, carries the current line's tint and bar, and its name for a screen reader ends `, holds the current branch`. Open folders above it are not marked. So the highlight is never lost.
9. **Priority branches** stay as today: first, in the list's order, numbered, flat, full name. They are not counted in any folder and do not make one exist.
10. **The filter.** While the filter field has text, the lists are flat with full names, exactly as today (a remote's branches under it then also show their name without the remote's, per Part 1). Emptying the field brings the folders and their folds back.
11. **HEAD's own line** (detached, or a branch with no commits) stays first and flat.
12. **One list of lines.** What is drawn, what a section's height counts, what the drop hit test finds and what the keyboard walks are the same list of visible lines: a folder's line is one line, a branch inside a folded folder is none. The number in a section's heading keeps counting what it counts today.
13. A name with an empty part (`a//b`, a trailing `/`) cannot be a branch in Git; if one arrives anyway it is a plain line with its full name.

## Part 4. The working row hides while there is nothing to say

**What stays as it is.** "No commit selected" still means "the working changes are what the right side shows", and that is still kept with the tab as today. No new state is added beside it.

**When the row is shown.** The row pinned above the graph is in the layout when the first status has been read **and** any of these holds; otherwise it is not in the layout at all and the graph starts where the row was:

- the status has at least one unstaged, staged, untracked or conflicted file;
- an operation is in progress (a merge, rebase, cherry-pick or revert that has stopped);
- something is being dragged that could be dropped on it (as today's `Drop X here…`);
- no commit is selected (the working changes are what the right side shows).

**When the selection leaves the working changes by itself.** So that the last line does not keep the row up for nothing, the commit HEAD points at (a detached HEAD's commit included) becomes the selection at exactly these moments, and only when the tree is clean, no operation is in progress and no commit is selected:

- the first status of an opened repository arrives;
- the status goes from having files to having none (a discard, a stash, a commit made outside the app);
- a commit or an amend made in the commit box succeeds.
- (added on 2026-12-24 while building, my call) the graph drops the selection because its commit is no longer there (a reset, an undo, a rebase, an amend made outside the app). Without this a clean, idle repository would show the row saying `No changes` after every reset.

The commit is selected by its id, as a click on its row selects it; nothing scrolls. The details show it whether or not the graph being shown has its row. A repository with no commits has no such commit: the working changes stay shown and so does the row (`No changes`). (call)

Everything that asks for the working changes today keeps doing so and by that shows the row, clean tree or not, until a commit is selected or one of the moments above comes: `← Working changes`, `Commit…`, `Amend last commit…`, showing a file's diff.

**No shift under a menu.** While a menu is open (a reference's, a commit's, the drop menu), whether the row is shown is held as it was when the menu opened and brought up to date when it closes. A drag's row therefore stays through its drop menu.

**What changes around it:**

- **Keyboard.** Up from the graph's first row goes to the working row only when it is shown.
- **The preview sentence.** An action about to be chosen (a focused menu entry) shows its sentence in the row today. While the row is not shown, the sentence is shown in the graph's header line, over the column titles, in the accent colour, for as long as the preview lasts; nothing moves. The polite live region that says the sentence is always in the document. While the row is shown, the sentence is in the row as today. (call)
- **A drag.** The row comes into the layout when the drag begins to offer it, which moves the graph down by one row, once. The row's box is read at each pointer move (as the drop hit test already does), so a row that arrives during a drag takes the drop. (call: the simple way; see Known limits)
- **`Amend last commit…`** already exists in the palette (`changes.amend`): it opens the working changes with `Amend` turned on in the commit box, which fills the box with the last commit's message. It is unchanged. New: the same action, with the same words and the same preview, is an entry on the menu of the commit HEAD points at in the graph. No new command in the core, no second palette entry.

## Part 5. The graph shows where the remote is

```
local and remote on the same commit        one pill
  ●  ( main [gh] )                         the local pill, then the server's icon

local ahead of its remote                  two pills, on two rows
  ●  ( main )                              local: no icon
  │
  ●  ( [gh] origin/main )                  remote: outlined as today, the icon first
```

- **A remote branch's pill** starts with its server's icon (the icon of the remote it belongs to: GitHub, GitLab, Bitbucket, or the generic server glyph; a branch of no configured remote gets the generic glyph), then its full name (`origin/main`), outlined and muted as today. The icon is in the pill's text colour. The full name stays because two remotes on the same server differ only by name. (call)
- **A local branch's counterparts.** For each configured remote, at most one of its branches is the local branch's counterpart there: the branch's upstream when it is on that remote; otherwise the branch of the same name on that remote.
- **Folding.** A counterpart is "on the same commit" when the references read gives both the same commit id; a remote branch with no commit id is never on the same commit. Then the local branch's pill ends with that server's icon (one icon per kind of server, at most three then `+N`, as the pill already does), and the remote branch's pill is left out on the row that carries that local branch's pill. A remote pill is never left out on a row that does not carry the pill of a local branch it is the counterpart of, so a pill cannot vanish while the graph's rows are older than the references. When no counterpart is on the same commit, the local pill carries no icon. This replaces today's rule (an icon whenever the branch exists on the remote).
- **What a folded pill still tells.** Its hover card says `On origin (github.com)` per remote folded into it, as today; the row's spoken description says `main, on origin`. The folded remote branch is still in the left panel, where its line, menu and drag are unchanged. In the graph, the folded pill is the local branch for clicking, dragging and its menu.
- **Narrow columns.** A remote pill shortens its name first and keeps its icon; with no room for even the icon the pill is among the hidden labels, as any pill. A local pill with icons behaves as today.
- **Everything that places a pill uses one rule**: drawing, the hit test for clicks, menus and drags, the count of hidden labels, the hover card and the spoken description all skip a folded remote label and all give a remote pill its icon's room.
- **Cost.** Which remote labels are folded and which icon each remote label carries are worked out once per read of the references, into lookups the drawing reads; a frame allocates nothing and a pointer move compares numbers, as today.
- A remote's `HEAD` pointer (`origin/HEAD`), where the graph labels it, is a remote pill like any other: it gets the icon and is never folded. Other worktrees' pills and tags are untouched.

## Exact words

- `Amend last commit…`: the existing palette action (`changes.amend`), now also on the menu of the commit HEAD points at.
- Screen reader endings: `, main worktree`; `, shown in this window`; `, holds the current branch`; a folder's name `NAME, folder, N branches` (`1 branch` cannot occur: a folder holds at least two).
- A remote's fold arrow is a button named `Branches of NAME` (the builder's wording, kept).
- Unchanged and still used: `active`, `no branches yet`, `locked`, `missing`, `The main worktree cannot be removed.`, `On NAME (HOST)`, `Working changes`.
- Removed from the interface: the chips `main worktree` and `here`.

## Left to the builder

- The "home" icon's drawing, in the style of the panel's other icons.
- How the tree of lines is built and kept (one pass per change of references, filter or fold), and the shape of the fold store.
- Where in the graph's header line the preview sentence sits and how it is cut when long.
- How tests are split. They must cover at least: the folder rule (two or more, deeper levels, joined levels, priority branches left out, the filter's flat list); that the panel's drop hit test and its drawn lines agree with folders folded and open; the current branch's highlight on a folded folder; each condition of the working row's list, before and after the first status; that a hover or a focused menu entry alone never shows it; that an open menu holds it; each of the three moments the selection moves to HEAD's commit, and that it does not move while there are files, an operation, or no commits; a drop on a row that arrived during the drag; `Amend last commit…` from the commit's menu opening the box with `Amend` on; pill folding for upstream and same-name counterparts, one and several remotes, same and different commits; a remote pill kept when its local branch's pill is on another row; that drawing, hit test, hidden count, card and spoken text agree; the narrowest column.
- The smoke list (`docs/smoke/`), one section per part.

## Known limits, accepted

- The palette and the toolbar's menus do not hold the row's state as a reference's menu, a commit's and the drop menu do: a row can arrive or leave under an open palette. (call)
- Section folds (LOCAL, REMOTE, …) are lost on a tab switch, as before this work; folder and remote folds last for the app's run, per repository, and not across restarts.
- With the tree clean, the selection may move to HEAD's commit once while a menu is open; the layout is held.

- A remote branch outside the scope being shown is not in the graph, so "where is origin" has no pill there; the left panel's line still jumps to it.
- Folding a folder does not fold the same prefix under another remote or under LOCAL.
- The row appearing when a drag begins moves the graph down by one row, once; so does a status change while the pointer rests on the graph with no menu open.
- For the moment between a read of the references and the graph's rows catching up, a local pill may carry an icon while its remote's pill is still on another row.

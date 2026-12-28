# Git flow

Git flow is a way of working with a production branch, a development branch, and short-lived
feature, release and hotfix branches.
GitPerseus sets it up, starts these branches and finishes them, with its own steps.
It never runs a separate git flow program.

## The Git flow menu

Press **Git flow** in the toolbar.
What it offers depends on the repository:

- Not set up: **Set up git flow…**.
  In a repository with no commit, it is disabled with `Make a first commit before setting up git
  flow.`
- Set up, but a branch it names is gone: `Git flow names a branch that does not exist: NAME`,
  and **Git flow settings…**.
- Ready: **Start a feature…**, **Start a release…**, **Start a hotfix…**, then `Finish KIND
  NAME…` when the current branch is a flow branch, then **Git flow settings…**.

The palette offers `Git flow: set up…` or `Git flow: settings…`, the three `Git flow: start
a …` entries, and `Git flow: finish a branch…`.

## Set up git flow

1. Choose **Set up git flow…**.
2. Choose the **Production branch**.
   It is `main` when there is one, else `master`, else the current branch.
3. Type the **Development branch**.
   It is `develop` at first.
   When it does not exist, the form says, for example, `develop does not exist yet: it is
   created from main.`
   It is created from the active remote's branch of that name when there is one, else from the
   production branch.
4. Check the prefixes: **Feature** `feature/`, **Release** `release/`, **Hotfix** `hotfix/`,
   and **Version tag**, empty at first.
5. Press **Set up git flow**.

When the development branch does not exist, it is created first, as a step of its own.
The settings are written to the repository's own Git configuration, under `gitflow.`.
Setting up cannot be undone with ⌘Z (Ctrl+Z on Windows and Linux).
To change the settings later, choose **Git flow settings…**, or open [Settings](settings.md),
section **Git flow**, and press **Save**.

The production and development branches are added at the end of the priority branches, unless
they are on that list already (by name, or matched by a pattern on it, even a pattern whose
matches are past the 16th place) or the earlier settings named them, and only while the list has
room for them (it holds at most 16).
When the list's patterns already stand for 16 branches, a branch added this way gets no place;
the **Priority branches** dialog then says `past the 16th place` for it.
See [Branches](branches.md#priority-branches).

## Start a branch

1. Choose **Start a feature…**, **Start a release…** or **Start a hotfix…**.
2. Type the **Name** (for a feature) or the **Version** (for a release or a hotfix).
3. The dialog shows what is made, for example `feature/login, from develop`.
   A feature and a release start from the development branch; a hotfix from the production
   branch.
4. Press `Start feature` (or release, hotfix).

The branch is created and you are switched to it.
When the starting branch is behind its upstream, the dialog says, for example, `develop is 2
commits behind origin/develop. Pull it first if this should start from the newest develop.`

Only one release and one hotfix can be open at a time.
Features have no such limit.

## Finish a branch

1. Choose `Finish KIND NAME…`:
   - in the **Git flow** menu, for the current branch;
   - on any flow branch's menu in the left panel or the graph;
   - or choose `Git flow: finish a branch…` in the palette, then the branch.
   You do not need to switch to the branch first: the steps switch where they must.
2. The dialog says `Working out what is left…`, then lists the steps, numbered.
   For example: `Switch to main`, `Merge release/1.4.0 into main`, `Tag main as 1.4.0`, `Switch
   to develop`, `Merge release/1.4.0 into develop`, `Delete release/1.4.0`.
   A switch is left out when HEAD is already on that branch.
3. For a release or a hotfix, check the tag's **Message**.
   It is `Release NAME` or `Hotfix NAME` at first.
4. Press `Finish release` (or feature, hotfix).

What finishing does:

- A feature is merged into the development branch, then deleted.
- A release or a hotfix is merged into the production branch, tagged there with an annotated
  tag, merged into the development branch, then deleted.
  The tag is the version tag prefix followed by the name.
- Steps that are already done are left out: `Already done: …`.

The dialog says: `Each is a step of its own and can be undone on its own. Every merge here makes
a merge commit. Nothing is pushed.`
When a branch it merges into is behind its upstream, the dialog says so, for example `main is 2
commits behind origin/main. Pull it first, or the release is merged into an old main.`
The steps then run one after another; while they run, no other change can start.

When every step ran, a notice says, for example, `Finished release 1.4.0. Not pushed: main,
develop, tag 1.4.0.`
Push them yourself; see [Pull, push and fetch](sync.md).

Finishing never pushes and never fetches.

## When finishing stops

When a step stops, for example on a conflict, the rest wait.
A notice says, for example: `Finishing release 1.4.0 stopped at step 2 of 6: Merge
release/1.4.0 into main. When that is sorted out, finish it again: it carries on from there.`
It has a `Finish release 1.4.0…` button.
Resolve the conflict and press **Continue** on the banner (see [Conflicts](conflicts.md)), or
**Abort** to leave that merge undone.
Then press `Finish release 1.4.0…` again: the dialog works out again what is left, and the
steps already done are left out.

## If something goes wrong

- `Commit or stash your changes first.`
  Finishing needs a clean working tree.
  See [Committing](committing.md) or [Stashes](stashes.md).
- `A merge is in progress. Continue or abort it first.`
  Use the conflict banner first.
- `Some files have unresolved conflicts. Resolve them first.`
- `NAME is checked out in the worktree at FOLDER.`
  A branch the finish switches to, or the flow branch itself, is checked out in another
  worktree.
  Switch that worktree to another branch first.
- `NAME is not the current branch any more. Finish again: it carries on from where things are.`
  Something switched branch between two steps; open the finish dialog again.
- `Finish release/1.4.0 first: git flow keeps one release open at a time.`
  Finish or delete the open release (or hotfix) first.
- `A branch named feature/login exists.`
  Choose another name.
- `Tag 1.4.0 exists already.`
  Choose another version.
- `A tag needs a message.`
  Type a message for the tag.
- `The production and development branches must be two different branches.`
- `A prefix cannot be empty.`
- `The feature and release prefixes overlap: one begins with the other.` (or another pair)
  Make the prefixes distinct.
- `The development branch cannot begin with the feature prefix.` (or another role and prefix)
  Choose a branch outside the prefixes.
- `Git flow names a branch that does not exist: NAME`
  Open **Git flow settings…** and choose a branch that exists.

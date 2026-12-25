# Git flow

Git flow is a way of working with a production branch, a development branch, and short-lived
feature, release and hotfix branches.
memegit sets it up, starts these branches and finishes them, with its own steps.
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

The settings are written to the repository's own Git configuration, under `gitflow.`.
To change them later, choose **Git flow settings…**, or open [Settings](settings.md), section
**Git flow**, and press **Save**.

## Start a branch

1. Choose **Start a feature…**, **Start a release…** or **Start a hotfix…**.
2. Type the **Name** (for a feature) or the **Version** (for a release or a hotfix).
3. The dialog shows what is made, for example `feature/login, from develop`.
   A feature and a release start from the development branch; a hotfix from the production
   branch.
4. Press `Start feature` (or release, hotfix).

The branch is created and you are switched to it.
When the starting branch is behind its upstream, the dialog says so and suggests pulling it
first.

Only one release and one hotfix can be open at a time.
Features have no such limit.

## Finish a branch

1. Switch to the flow branch, then choose `Finish KIND NAME…` in the **Git flow** menu or on
   the branch's menu.
   Or choose `Git flow: finish a branch…` in the palette.
2. The dialog says `Working out what is left…`, then lists the steps, numbered.
   For example: `Switch to main`, `Merge release/1.4.0 into main`, `Tag main as 1.4.0`, `Merge
   release/1.4.0 into develop`, `Delete release/1.4.0`.
3. For a release or a hotfix, check the tag's **Message**.
   It is `Release NAME` or `Hotfix NAME` at first.
4. Press `Finish release` (or feature, hotfix).

What finishing does:

- A feature is merged into the development branch, then deleted.
- A release or a hotfix is merged into the production branch, tagged there, merged into the
  development branch, then deleted.
- Steps that are already done are left out: `Already done: …`.

The dialog says: `Each is a step of its own and can be undone on its own. Every merge here makes
a merge commit. Nothing is pushed.`
When the branches involved are behind their upstreams, the dialog says so first.

When every step ran, a notice says, for example, `Finished release 1.4.0. Not pushed: main,
develop, tag 1.4.0.`
Push them yourself; see [Pull, push and fetch](sync.md).

Finishing never pushes and never fetches.

## When finishing stops

When a step stops, for example on a conflict, the rest wait.
A notice says, for example: `Finishing release 1.4.0 stopped at step 2 of 5: Merge
release/1.4.0 into main. When that is sorted out, finish it again: it carries on from there.`
It has a `Finish release 1.4.0…` button.
Resolve the conflict and continue the merge from the banner (see [Conflicts](conflicts.md)),
then finish again: the steps already done are left out.

## If something goes wrong

- `Commit or stash your changes first.`
  Finishing needs a clean working tree.
  See [Committing](committing.md) or [Stashes](stashes.md).
- `A merge is in progress. Continue or abort it first.`
  Use the conflict banner first.
- `Some files have unresolved conflicts. Resolve them first.`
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
- `Git flow names a branch that does not exist: NAME`
  Open **Git flow settings…** and choose a branch that exists.

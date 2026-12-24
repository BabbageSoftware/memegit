# Priority branches and git flow

The owner, 2026-12-23: "implement git flow feature into this. then I also need you to add branch
priority that basically just shows these branches on top of the list in the left menu panel. We
should be able to select our 'priority' branches and define the order (from most significant to
less, 1st is most significant). these should then be shown in that order in the menu. Git tree
must also reflect this, left branch is most significant one, and so on."

Asked how much git flow, the owner chose the full classic set: set up, then start and finish for
feature, release and hotfix.

## Intent

A team that works by git flow has a few branches that matter more than the rest (`main`,
`develop`) and a fixed routine around them. Two things follow:

1. **Priority branches.** The person says which branches matter most and in what order. The left
   panel and the graph then keep that order: first on top, first on the left. The graph reads like
   the git-flow diagram, with `main` as the leftmost line.
2. **Git flow.** The app runs the routine: set up, start a feature, release or hotfix, finish it.
   Every Git command it runs is one the person can see, and every step can be undone like any
   other.

The two meet at one point: setting up git flow puts the production and development branches on
the priority list.

They are built one after the other, priority branches first, each with its own plan.

## Today

- The left panel lists local branches by name. Nothing about a repository's branches is saved by
  the app except the active remote.
- In the graph a lane belongs to no branch: the newest commit takes the leftmost free lane, so
  `main` moves right whenever another branch has newer commits.
- Nothing knows about git flow. The writes it is made of exist (new branch and switch, switch,
  merge, delete a branch), each a step with a receipt and an undo. Two are missing: the app cannot
  make a tag, and Push never sends tags.

---

# Part 1: Priority branches

## What the person gets

### The list

An ordered list of local branch names, one list per repository. The first is the most significant.
At most 16 names.

It is the app's own setting, kept in the app's settings file per repository (the worktrees of one
repository share one list). It is not written into the repository, it is not a step, and it does
not wait for a running write.

A name stays on the list when its branch is gone (deleted, or renamed outside the app): it takes
no place anywhere until a branch of that name exists again. A branch renamed in the app keeps its
place under its new name, and gets its old name back on the list when that rename is undone.

### Choosing and ordering

- A local branch's menu: `Make NAME a priority branch` (adds it at the end of the list), or
  `Remove NAME from the priority branches` when it is one; and `Priority branches…`.
- The palette: `Priority branches…` (id `branch.priority`).
- The dialog `Priority branches`:

  ```
  Priority branches
  The first is the most significant: on top in the list, leftmost in the graph.

   1  main                        ↑  ↓  ✕
      staging   no such branch    ↑  ↓  ✕
   2  develop                     ↑  ↓  ✕

   Add a branch: [ choose a local branch      v ]

                                         [Done]
  ```

  A name with no branch has no number. The others are numbered by their place among the
  branches that exist: the number the left panel and the graph use.
  `↑` and `↓` move a name one place, `✕` takes it off the list; each has a spoken label naming the
  branch (`Move develop up`). The picker lists the local branches not on the list. Every press
  takes effect at once: the left panel and the graph behind the dialog follow. There is no Cancel.

### The left panel

Under `LOCAL`, the priority branches that exist come first, in list order, each with its number;
every other branch follows by name, as today.

```
▾ LOCAL
   1  main                 ↓2
   2  develop          ●   ↑1
      feature/login
      release/1.4.0
```

- The number is the branch's place among the priority branches that exist (a name with no branch
  is skipped), so it is also its lane in the graph.
- A line of HEAD's own (detached, or a branch with no commits) stays first, as today.
- The filter keeps the order among the lines it keeps.
- Everything else about a line is unchanged: click, double-click, drag, drop, menu, counts.

### The graph

Each priority branch that exists owns one lane: the first the leftmost, the second next to it, and
so on. Call them the priority lanes; with `k` such branches they are the `k` leftmost.

- **A branch's line** is what its lane holds: the commits reached from the branch's tip by
  following first parents. When the branch's upstream is ahead of it and the branch has nothing of
  its own (`↓N`, no `↑`), the line starts at the upstream's tip instead, so commits just fetched
  on `main` appear in `main`'s lane. Telling this reads at most 1,000 commits (or the commit
  limit, if smaller); when that is not enough, the line starts at the branch's own tip until the
  branch is updated. The bound counts commits read, not first-parent steps, so a history with
  many merges reaches it sooner. The panel's `↓` count can then be larger than 1,000 while the
  graph treats the branch as not behind.
- **A commit on more than one line** belongs to the first of those branches in list order. So
  `main`'s line runs the whole way down; `develop`'s line runs from its tip to the commit where it
  meets `main`'s line, and bends into `main`'s lane there.
- **Every other commit** takes the leftmost free lane to the right of the priority lanes, by
  today's rule. No other line runs in a priority lane, except a branch's own line going on down
  to the commit where it meets a more significant one.
- **A priority lane is kept in every scope** (`All`, `Current branch`, `Mine`), also when none of
  the branch's commits is in view (out of the scope, or older than the commit limit): the lane is
  then empty. A commit of a priority branch's line is in its lane whenever it is shown, whatever
  the scope starts from.
- **Colour.** A priority branch's line has the colour of its place (the first branch colour 0,
  the second colour 1), so it is the same after every refresh. Other lines take colours from `k`
  on, as today.
- Changing the list rebuilds the graph the way changing the scope does, keeping the selection.
- With an empty list, and with a list none of whose names is a branch, the graph is exactly
  today's, row for row.

## Rules

- The list from the settings file is untrusted: names that are not valid branch names, repeats
  and anything past 16 are dropped on reading; the rest of the file is kept.
- Speed. With no priority branch the walk does nothing more than today. With some, the first rows
  of the graph must not wait for a pass over history: learning which commits are on a branch's
  line may read at most the commit limit of commits per branch, and no more than the walk needs
  for the rows it is placing. The graph's bench and launch gates hold. Where the two rules
  disagree the speed rule wins: a commit further than the commit limit of first-parent steps
  below its branch's tip (possible in `Current branch`) is placed as an ordinary commit. That
  counts only the reads a line makes of its own: a line goes on through commits the walk has
  read anyway, at no extra read, however far below its tip. Only a line that would need reads
  of its own past the limit stops there.
- The compact layout record and its replay from checkpoints stay; a row's lines mean what they
  mean today, so the drawing code changes only where it counts lanes.
- Both walks (the usual one, and the exact one used when commit times are out of order) follow
  the same rule.

---

# Part 2: Git flow

## What the person gets

Git flow here is the classic model: a production branch (`main`), a development branch
(`develop`), and short-lived branches named by a prefix: features from and back into `develop`;
releases from `develop` into `main` and `develop`, with a tag; hotfixes from `main` into `main`
and `develop`, with a tag.

The settings are Git's own `gitflow.*` keys, the ones the `git flow` command line reads and
writes. A repository set up with that tool is set up for the app, and the other way round. The
tool does not have to be installed; the app never runs it.

### Where it is

- **Toolbar.** A `Git flow` button after `Branch`, opening a menu:
  - not set up: `Set up git flow…`;
  - set up: `Start a feature…`, `Start a release…`, `Start a hotfix…`; then
    `Finish feature NAME…` (or release, hotfix) when the current branch is one; then
    `Git flow settings…`.
- **A local branch's menu**, on a feature, release or hotfix branch: `Finish feature NAME…`.
- **The palette:** `Git flow: set up…` (`flow.setup`; `Git flow: settings…` once set up),
  `Git flow: start a feature…` (`flow.start.feature`), `…a release…` (`flow.start.release`),
  `…a hotfix…` (`flow.start.hotfix`), `Git flow: finish a branch…` (`flow.finish`, a picker of the
  feature, release and hotfix branches).

A repository counts as set up when `gitflow.branch.master` and `gitflow.branch.develop` name two
different local branches that exist, and the feature, release and hotfix prefixes are set, not
empty, and none begins with another. When the keys are there but a branch is not, the menu says
so in place of the start entries (`Git flow names a branch that does not exist: develop`) and
keeps `Git flow settings…`.

A branch is a feature, release or hotfix when its name begins with that prefix and something
follows; what follows is its name (`feature/login` is the feature `login`).

### Set up

```
Set up git flow

Production branch    [ main            v ]
Development branch   [ develop           ]   develop does not exist yet: it is created from main.

Prefixes
  Feature            [ feature/ ]
  Release            [ release/ ]
  Hotfix             [ hotfix/  ]
  Version tag        [          ]

                              [Cancel]  [Set up git flow]
```

- Defaults: what the repository's settings already say; else production `main`, or `master` when
  there is no `main`, or the current branch; development `develop`; prefixes as shown.
- A development branch that does not exist is created, without switching to it: from the active
  remote's branch of that name when there is one (and tracking it), else from the production
  branch. That is the usual `Create branch` step, with its undo.
- Then the settings are written to the repository's own configuration: one step,
  `Set up git flow`. The keys for bugfix and support branches, which the command-line tool
  expects, are written with its defaults when they are unset and left alone when set.
- Then the production and development branches not yet on the priority list are added at its
  end, production first. This happens on the first set up, and on a later `Save` only for a
  branch newly named there: a branch the person took off the list is not put back.
- Refused, with the reason under the field: a repository with no commits
  (`Make a first commit before setting up git flow.`); the same branch twice; a prefix that is
  empty, begins with another, or cannot begin a branch name. The version tag prefix may be empty.
- Opened on a repository that is set up, the dialog is `Git flow settings` with the button
  `Save`.

### Start

```
Start a release

Version   [ 1.4.0          ]
          release/1.4.0, from develop

                    [Cancel]  [Start release]
```

- A feature asks for a `Name`; a release and a hotfix for a `Version`.
- It makes the branch from the development branch (a hotfix: from the production branch) and
  switches to it: the existing `Create branch and switch` step, one receipt, one undo.
- Refused, under the field: a name the app's branch-name check refuses; a branch of that name
  exists; for a release or hotfix, the tag exists (`Tag 1.4.0 exists already.`); for a release,
  another release branch exists (`Finish release/1.3.0 first: git flow keeps one release open at
  a time.`), and the same for a hotfix.
- Said, not refused: `develop is 2 commits behind origin/develop. Pull it first if this should
  start from the newest develop.`

### Finish

```
Finish release 1.4.0

 1. Switch to main
 2. Merge release/1.4.0 into main
 3. Tag main as 1.4.0             Message  [ Release 1.4.0          ]
 4. Switch to develop
 5. Merge release/1.4.0 into develop
 6. Delete release/1.4.0

Each is a step of its own and can be undone on its own. Every merge here makes a merge commit.
Nothing is pushed.

                                  [Cancel]  [Finish release]
```

- A feature: switch to `develop`, merge the feature into it, delete the feature branch. A hotfix:
  as a release (message `Hotfix 1.4.1`).
- The tag is the version tag prefix followed by the version. It is an annotated tag on the commit
  the production branch is at when the step runs. The message cannot be empty.
- **The list is what is left to do**, worked out from the repository when the dialog opens:
  - a merge into a branch is left out when that branch already contains the flow branch's tip;
  - the tag is left out when a tag of that name exists;
  - the switch to the production branch is left out when its merge and its tag are both left
    out, or the person is already there;
  - the switch to the development branch is left out only when the person is already there. A
    finish always ends on the development branch, so the delete never meets the branch that is
    checked out. A feature that `develop` already contains, finished from the feature branch,
    is `Switch to develop`, then `Delete feature/NAME`.
  What was left out is said in one line under the list (`Already done: merged into main; tag
  1.4.0 exists.`). So a finish that stopped part-way is carried on by choosing Finish again.
- **Running.** The dialog closes and the steps run in order, each as it runs anywhere else: its
  own receipt, its own entry in the timeline, its own undo. The chain stops at the first step
  that fails, is refused, is cancelled or ends in conflicts. A conflict is handled as any
  conflict. One notice then says where it stopped, with a button that opens this dialog again:
  `Finishing release 1.4.0 stopped at step 2 of 6: Merge release/1.4.0 into main. When that is
  sorted out, finish it again: it carries on from there.` `[Finish release 1.4.0…]`
- **The merges** always make a merge commit (`--no-ff`), whatever the app's fast-forward setting
  says: the release and the feature stay visible as a bump on the line.
- **The delete** runs only when a fresh look at the repository, made after the merges, says the
  branch's tip is in every branch it had to be merged into. It is then a forced delete: Git's own
  check compares the branch with its upstream, which is the wrong question here.
- **The end.** One notification: `Finished release 1.4.0. Not pushed: main, develop, tag 1.4.0.`
  (a feature: `Finished feature login. Not pushed: develop.`).
- **Refused before anything runs** (the entry is disabled with the reason, and the dialog's
  button too): an operation is in progress (the words the other writes use); changes to tracked
  files are not committed (`Commit or stash your changes first.`); the settings name a branch
  that does not exist.
- **Said, not refused:** `main is 2 commits behind origin/main. Pull it first, or the release is
  merged into an old main.` The same for `develop`.

### Tags can be made and pushed

Two writes the finish needs and the app lacks:

- **Making an annotated tag** on a commit, with a message. A step, `Tag BRANCH as NAME`; undo
  deletes the tag when it is still where the step put it. Signing follows Git's own settings.
  Only the finish uses it.
- **`Push tag NAME`**, in a tag's menu and in the palette (`tag.push`, a picker of the tags):
  pushes that one tag to the active remote. Like Push it is a step that cannot be undone, and
  like Push it ends Cmd+Z for every step before it: the tag, and the merge it points at, have
  left this machine. It is disabled with Push's own reason when there is no remote, and a tag
  the remote refuses is reported with Git's words. No force.

## Rules

- The app decides what kind a branch is, and what is left of a finish, from the repository as it
  is now: settings, references, and which commit contains which. It keeps no record of a finish
  in progress.
- The core answers two questions with reads: the git-flow settings (sent with the references,
  read in-process, no Git process started; the references read's speed promise holds), and the
  plan for finishing a given branch (asked when the dialog opens, and again before the delete).
  The interface runs the plan's steps through the writes that exist, as dropping a branch on
  another does today: revisions are full reference names taken from the plan, never `HEAD`.
- A branch, tag or prefix from the interface or from the settings is untrusted: checked by the
  core as a reference name, and passed to Git so that it can never be read as an option.
- Every new write has its command preview, like every other write.
- A branch a finish has to switch to, or the flow branch itself, that is checked out in another
  worktree: the finish is refused before anything runs, with that worktree's path
  (`main is checked out in the worktree at PATH.`).

---

## Non-goals

- Bugfix and support branches. Their settings are kept for the command-line tool; their branches
  are ordinary branches to the app.
- Publishing or tracking a flow branch: `Push NAME` and `Pull NAME` exist on every branch.
- Pushing as part of a finish, and deleting the finished branch on the remote.
- Finishing by squash or by rebase; keeping the branch after a finish; several releases or
  hotfixes open at once.
- Fetching before a start or a finish, and refusing when a branch is behind its upstream.
- Grouping or marking flow branches in the left panel or the graph.
- A remote branch or a tag as a priority branch; a pattern (`release/*`) as a priority.
- Reordering the priority list by dragging in the left panel: a drag there already means
  "drop this branch on that one".
- Making a tag anywhere but in a finish.

## Anti-goals

- A finish that deletes a branch whose commits are on no other branch.
- A finish that runs a step its dialog did not list, or pushes anything.
- A graph whose first rows wait for the whole history because some branches have priority.
- Lanes that jump while the graph loads.
- A priority list that changes the repository, or the repository's undo timeline.

## Approaches

**Git flow**

- **A. A chain of the app's own steps, planned from the repository** (chosen). Start is one
  existing step; finish is up to six, each with its receipt and undo. A conflict stops the chain
  where any merge stops, and Finish again runs what is left. It reads and writes `gitflow.*`, so
  it works alongside the command-line tool without needing it.
- **B. One new step per finish**, with one undo. It needs its own record and undo planner across
  two merges, a tag and a deleted branch, and it has nowhere clean to stop when the second merge
  conflicts.
- **C. Run the `git flow` command line.** It must be installed, it is no longer maintained, its
  commands have no previews, and its prompts and half-finished states are its own.

**Where the priority list lives**

- **A. The app's settings, per repository** (chosen). A press takes effect at once, also while a
  push runs; nothing lands in the timeline. Cost: the list does not travel with the folder to
  another machine.
- **B. The repository's Git configuration**, like the active remote. It travels with the folder,
  but every reorder is a Git write: queued behind other writes, a step, a receipt, an undo.
- **C. A file of the app's inside the repository's Git folder.** A third place where the app
  keeps things, for no gain over A that the owner asked for.

**The graph**

- **A. A fixed lane per priority branch for its first-parent line** (chosen). Decided as each row
  is placed, so the graph still appears as it loads, and `main` is in the same place in every
  scope.
- **B. Start the walk from the priority branches first.** Does not do it: rows are in time
  order, and the newest commit still takes the leftmost free lane.
- **C. Lay out as today, then reorder the lanes.** Needs the whole walk before the first row can
  be drawn, or the rows move when it ends.

## Decided without the owner

Each is my call under the owner's standing delegation; each is one rule to change.

1. **A priority lane stays, empty, when its branch is not in view.** I first told the owner the
   lanes would close up. That needs approach C. Cost: an empty column on the left in such a view.
   Gain: a branch is in the same lane in every scope.
2. **`Push tag NAME` and making a tag are part of this**, because a release's tag could not leave
   the machine otherwise. Cost: scope.
3. **Setting up git flow cannot be undone** with Cmd+Z; `Git flow settings…` changes it. Creating
   `develop` can be undone. Cost: no way back to "not set up" from the app.
4. **A finish needs a clean working tree**, as the command-line tool does. Cost: a stash first,
   where a switch alone would have carried the changes along.
5. **One release and one hotfix open at a time**, as in the classic model.
6. **The back-merge into `develop` merges the release branch**, not the tag or `main`. Cost: the
   tag's commit is not an ancestor of `develop`, so `git describe` on `develop` does not see it.
7. **Flow merges always make a merge commit**, overriding the fast-forward setting.
8. **A finish never pushes and never fetches**; it says what is behind and what is not pushed.
9. **The priority dialog applies each press at once**, with no Cancel.
10. **The upstream's new commits count as the branch's line** when the branch has nothing of its
    own. Cost: none known; when the two have diverged the upstream's own commits are ordinary.
11. **The working row is unchanged**: its ring stays above the first lane, with its line to
    HEAD's commit. Cost: with priority branches the ring stands over `main`'s lane also when
    HEAD is elsewhere.
12. **Setting up git flow adds the two branches to the priority list**; taking them off again is
    the person's choice and is kept.
13. **At most 16 priority branches.**

## Words

Priority: menu `Make NAME a priority branch`, `Remove NAME from the priority branches`,
`Priority branches…`; dialog title `Priority branches`; help line `The first is the most
significant: on top in the list, leftmost in the graph.`; marks `no such branch`; labels
`Move NAME up`, `Move NAME down`, `Remove NAME from the priority branches`; `Add a branch:`;
`Done`.

Git flow: toolbar `Git flow`; `Set up git flow…`, `Git flow settings…`, `Start a feature…`,
`Start a release…`, `Start a hotfix…`, `Finish feature NAME…`, `Finish release NAME…`,
`Finish hotfix NAME…`; buttons `Set up git flow`, `Save`, `Start feature`, `Start release`,
`Start hotfix`, `Finish feature`, `Finish release`, `Finish hotfix`. Step titles: `Set up git
flow`, `Tag BRANCH as NAME`, `Push tag NAME`; the others are the existing steps' own. The
refusals, notes and notices are quoted where they appear above.

## Settled after the builder check

A reviewer read this design against the code before the owner saw it. My calls on what it asked:

- A finish always ends on the development branch (the delete is refused on the checked-out
  branch, so "leave out a switch whose merge is done" could not stand).
- `Push tag NAME` ends Cmd+Z for the steps before it, exactly as Push does.
- The priority list follows a rename in the app both ways: the rename, and its undo. The undo's
  result has to say which branch got which name back.
- A later `Save` of the git flow settings does not put back a branch taken off the priority list.
- The speed rule wins over "always in its lane" past the commit limit.
- Settled during the build: in the priority dialog a name with no branch shows no number; the
  others are numbered by their place among the branches that exist, as in the panel and graph.
- Settled during the build: the comparison of a branch with its upstream reads at most 1,000
  commits (or the commit limit, if smaller); past that the line starts at the branch's tip
  until the branch is updated, and the panel's `↓` count may exceed 1,000 meanwhile.
- Settled during the build: past the commit limit a line goes on through commits the walk has
  read anyway; only a line that would need reads of its own past the limit stops.

## Settled while planning Part 2

My calls, made against the code as it is after Part 1 and the worktrees work:

- The settings are read from every scope of Git's configuration, as the command-line tool reads
  them, and written to the repository's own.
- A repository is in one of three states: set up; naming a branch that does not exist; or not
  set up, which includes settings that are there but will not do (the same branch twice, an
  empty or overlapping prefix, a value that cannot be a reference name).
- `Push tag NAME` is a Push step that carries a tag, so it ends Cmd+Z by the rule Push already
  has. A tag the remote refuses is reported as `The remote refused tag NAME: ` and Git's words.
- Set up says of itself `Cannot be undone here: change it in Git flow settings.`
- The finish's merges and its delete are two thin writes of their own, with the step titles,
  previews and undo of Merge and Delete branch: a merge that always makes a merge commit, and a
  delete that makes the fresh look itself, inside its own write, and refuses with
  `NAME is not merged into TARGET yet.` The interface cannot ask for a weaker check.
- A finish holds the repository's write gate from its first step to its last: no other write
  from the app starts between two steps.
- Whether a branch contains another is read over at most 10,000 commits; past that the merge is
  listed and Git decides. The delete, past that limit, asks Git itself
  (`git merge-base --is-ancestor`), so a branch that is merged is never called unmerged.
- A development branch made from the active remote's branch tracks it when Git's own
  `branch.autoSetupMerge` says so (Git's default), as every branch the app makes from a remote
  branch.
- "Behind" in the notes of start and finish counts against the branch's configured upstream.
- The palette lists the three starts only once git flow is set up. The toolbar's `Git flow`
  button waits while a write runs, as its neighbours do.
- The notice of a finish that stopped stays until it is dismissed.
- The setup dialog says three more things under its fields: `The production and development
  branches must be two different branches.`, `A prefix cannot be empty.`, and the core's own
  refusals of a name or prefix that cannot be a reference name.

## Settled during the build of Part 2

My calls, made while the six tasks were built and reviewed:

- The production and the development branch cannot begin with the feature, release or hotfix
  prefix: such settings read as not set up, set up refuses them
  (`The production branch cannot begin with the release prefix.`), and those two branches are
  never offered a finish. Without this a production branch named `release/prod` could be
  finished, and deleted, as a release.
- Set up asks the core to check the settings before it creates the development branch: a
  setting that is refused creates nothing. A dialog that was closed starts no further write, and
  a refusal that arrives after it closed is shown as a notice.
- Two prefixes that overlap are refused by name:
  `The feature and release prefixes overlap: one begins with the other.`
- A set up refused before Git ran has nothing to undo; one that ran says, on the timeline,
  `cannot be undone: change it in Git flow settings`.
- With no `main`, no `master` and no current branch, the production default is the first local
  branch.
- A second press on the `Git flow` button closes its menu.
- The tag is made with `git tag -a --cleanup=whitespace -F - --end-of-options NAME TARGET^{commit}`:
  the message is kept as written (a line beginning with `#` is not a comment), and the tag is
  put on the commit, never on another tag.
- The finish's merge says where it merges: it is refused unless the current branch is the one
  the plan merges into (`NAME is not the current branch any more. Finish again: it carries on
  from where things are.`). The current branch can change under a finish from a terminal.
- The plan for a branch that is not there is an error, in the words of Delete branch
  (`There is no branch named “NAME”.`). What is already done is listed in step order.
- The finish dialog asks for the plan again whenever the references or the status change, and
  keeps what was typed. The tag's message is `Release NAME` or `Hotfix NAME` by default.
- A finish that was stopped by a failure, a cancel or a conflict says so in one notice with a
  button that opens the finish again, from any tab. Closing the repository's tab while a finish
  runs ends it after the step in flight, with no notice; the question asked before closing says
  `The finish stops there.`
- Set up and the three starts show the command preview of their write. Finish shows none: it is
  several writes, each with its own.
- Set up puts the two branches on the priority list unless the repository was already set up
  before it: a repository whose settings were missing, incomplete or naming a missing branch
  gets both; one that was set up keeps its list, plus a branch newly named.
- React is built into a chunk of its own, loaded with the page, so that no single file of the
  interface passes the build tool's size warning.

## Left to the builder

- How the walk learns which commits are on a priority branch's line, within the speed rule; how
  the layout record carries a reserved lane; the exact form of the per-repository setting and
  what names a repository in it.
- How the number is drawn on a line of the left panel within its one layout function; the
  toolbar button's icon; the dialogs' layout within the app's modal.
- The exact Git arguments of the new writes, and whether `Set up git flow` is one Git command or
  several, provided each has its preview and no name can be read as an option.
- How the finish plan is shaped between the core and the interface, and where the chain's code
  lives, provided the interface runs only steps the dialog listed.
- The smoke list for both parts (`docs/smoke/`), in the form of the earlier ones.

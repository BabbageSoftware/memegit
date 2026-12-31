# Pull, push and fetch

Fetch brings in what is new on the remotes.
Pull brings it into a branch.
Push sends a branch's commits to its remote.

## The toolbar buttons

The toolbar has **Fetch**, **Pull** with an arrow beside it, and **Push**.
Each button's tip says what it will do, once the branches have been read.
All three are disabled with `Add a remote first: the plus beside REMOTE` while the repository
has no remote.
While a fetch, pull or push runs, the other buttons wait; the running one's progress and
**Cancel** are at the left end of the status bar.

### Fetch

**Fetch** fetches every remote, one after the other.
Its tip says `Fetch every remote and remove remote branches that are gone from it`.
Once the repository has been fetched in this run of the app, the tip adds `Last fetched` and the
time.
One remote failing does not stop the others.
A fetch cannot be undone, and there is nothing to undo.

To fetch one remote only, choose `Fetch NAME` on the remote's menu in the left panel.

### Pull

**Pull** pulls the current branch's upstream into it.
Its tip names both, for example `Pull origin/main into main (fast-forward if possible)`.

When the upstream is on a remote, the app first fetches that remote.
Then it joins the upstream into the branch in the way the pull says:

- `Pull (fast-forward if possible)`: a merge that moves the branch forward when it can, else a
  merge commit;
- `Pull (fast-forward only)`: moves the branch forward, or fails;
- `Pull (rebase)`: replays your commits on top of the upstream.

**Pull** runs your default pull.
The arrow beside it (`Pull options`) opens a menu with `Fetch all` and the three pulls.
The default one ends with ` (default)`.
A pull chosen from the menu runs once; the default stays as it is.
To change the default, open [Settings](settings.md), section **General**, row **Default pull**.
At first it is `Pull (fast-forward if possible)`.

Your own Git settings for pulls do not decide; the pull you chose does.
A branch with no commits yet takes the upstream's commit.
A pull that meets conflicts stops; see [Conflicts](conflicts.md).
Undo takes the branch back to where it was; what was fetched stays.
See [Undo](undo.md).

**Pull** is disabled with `NAME has no upstream. Set one from its menu.` when the current branch
has no upstream.
Until the branches have been read, the tips are general: `Pull the upstream branch into the
current branch (…)` and `Push the current branch`.
See [Branches](branches.md) to set one.

### Push

**Push** pushes the current branch to its upstream, when the upstream is a remote branch with the
branch's own name.
Its tip says, for example, `Push main to origin/main`.
Otherwise the push asks where; see [Choose where a push goes](#choose-where-a-push-goes).

- A push follows the branch's upstream, never the active remote.
- A push never sends tags.
- A push cannot be undone, and once it succeeds, the steps before it can no longer be undone
  either.

## Pull or push one branch

Every local branch's menu has `Pull NAME` and `Push NAME`, the current branch's included.
The palette has `Pull a branch…` and `Push a branch…`.

- `Pull NAME` on the current branch is the toolbar's **Pull**.
- `Pull NAME` on another branch moves it forward to its upstream, by a fast-forward only.
  Nothing is checked out: your files, HEAD and the staged changes are not touched.
  Its tip says `(fast-forward only)`.
- `Pull NAME` is disabled on a branch checked out in another worktree.
- `Push NAME` pushes that branch to its upstream, whether or not it is checked out, by the same
  rule as **Push**: at once only to a remote branch with the branch's own name.

You can also drag a local branch onto a remote branch: the menu offers `Push LOCAL to
REMOTE/NAME`, with the tip `Its upstream stays as it is`.

## Choose where a push goes

The push asks where it goes when the branch's upstream is not a remote branch with the branch's
own name:

- the branch has no upstream;
- its upstream is another local branch;
- its upstream is a remote branch with another name, for example `feature/x` with the upstream
  `origin/main`.

The app never pushes to a branch with another name without asking.
The entry then reads `Push NAME…`, and its tip `Push NAME… (choose where)`.

1. The dialog `Push NAME` opens, even when there is one remote.
2. Choose the **Remote**.
   The active remote is chosen.
3. Check the **Branch name**.
   It is the branch's own name.
4. Press **Push**.

What happens next depends on the branch's upstream:

- A branch with no upstream gets that remote branch as its upstream, so the next push goes there
  at once.
- A branch whose upstream is another local branch keeps that upstream.
  The push asks where again each time.
- A branch whose upstream is a remote branch with another name is told so under the fields:
  `NAME's upstream is REMOTE/OTHER, a branch with another name. Pushing makes the branch chosen
  here its upstream.`
  To push to that upstream after all, press `Use REMOTE/OTHER`: it fills in both fields.

A branch with no commits yet has nothing to push; the app says so at once.

## Automatic fetch

GitPerseus fetches the repository of the active tab in the background.

- Set how often in [Settings](settings.md), section **General**, row **Auto fetch**: `every 60
  seconds` by default.
- 0 turns it off.
  Any other value is kept from 10 to 3600 seconds.
- Only the active tab's repository is fetched.
  A tab you switch to whose last fetch is older than the interval is fetched at once.
- Nothing runs while the window is hidden.
  When it is shown again and a fetch is due, one runs at once.
- A background fetch never asks for a password.
  A remote that needs one fails, unless your GitHub sign-in answers it (see
  [GitHub](github.md)).
- When one of your changes is running, the background fetch is skipped and tried again 10
  seconds later.
  A change you start while it runs stops it.
- A background fetch still running when you switch to another tab, or when the window is
  hidden, is stopped; that does not count as a failure.
- It shows no progress and disables no button.
- A fetch by hand (Fetch, Fetch all, Pull, Push) restarts the interval.
- A background fetch that shows no progress for 30 seconds, or is still running after 5
  minutes, is stopped and counts as failed. One that is still downloading is let finish.

The setting's help says: `0 turns it off. A background fetch never asks for a password and never
interrupts what you are doing.`

When background fetches fail, the status bar shows `Auto fetch failing`, and one notification
says `Auto fetch failed for REPOSITORY`.
Later failures of the same streak stay quiet.
The first fetch that succeeds clears it.

## Passwords and prompts

When Git or SSH asks for a user name, a password, a passphrase or a yes/no answer, a dialog
appears above everything else.

- Its title says who asks, for example `Fetch in the repository “app” asks for a secret`.
- Under it is the question in Git's or the server's own words, with the line `The text above
  comes from Git or the server. Refusing answers nothing, so the fetch fails to sign in.`
- A secret is typed in a masked field.
- Press **Send** to answer, or **Refuse** (or Escape) to answer nothing.
- **Send** does nothing for a short moment after the dialog appears, so typing meant for
  elsewhere is not sent.
- One question is shown at a time; the dialog says how many more are waiting.

A secret is masked, with no way to show it.
What you type is never logged, and the app keeps none of it once the dialog closes.
If the operation ends before you answer, the title says, for example, `Fetch in the repository
“app” no longer needs this.`, and the dialog says `Nothing was sent. The fetch ended or was
cancelled before an answer.`, with **Close**.
It also says `Stop typing to close this with the keyboard.`
A question unanswered for five minutes is cancelled.

When you are connected to GitHub, HTTPS addresses on `github.com` are answered by your sign-in
instead.
See [GitHub](github.md).

## Cancel a fetch, pull or push

The left end of the status bar shows the shown tab's running fetch, pull or push: what runs,
Git's phase and percentage, for example `Fetching origin · Receiving objects 42%`, and **Cancel**.
One running in another tab is there too, behind a **+N** button when the shown tab runs
something as well; the list it opens has a **Cancel** for each.
**Cancel** works while a dialog or a password prompt is open.
A cancelled run says so for a few seconds, then goes.
A cancellation is not an error.

## When a push is refused

When the remote branch has commits that your branch does not have, the push is refused.
A notice says, for example: `Pushing main in app was refused. The push was refused: origin/main
has commits that this branch does not have. Pull first, or force push with a lease.`

Usually, pull first, then push again.

When the refused repository's tab is the one shown, the app asks at once whether to force the
push.
When another tab is shown, only the notice appears; press **Force push…** on it to be asked.
The notice keeps its button until the forced push is sent, so you can always come back to the
question.

To replace the remote branch with yours:

1. The confirmation `Force push main to origin/main?` opens by itself, or when you press **Force
   push…** on the notice.
   Nothing is forced until you have answered two questions.
2. It explains that `Force pushing runs git push --force-with-lease.`
   Commits on the remote branch that your branch does not contain are removed from it, including
   commits other people pushed there.
3. It also names the lease: the push goes ahead only if the remote branch is still at the commit
   your copy shows.
   If anyone has pushed since, the push is refused and nothing is overwritten.
4. Press **Force push**, or **Cancel**.
5. A last confirmation asks `Replace origin/main for good?`.
   It says that the commits the push removes are removed for everyone, and that the app cannot
   undo a push.
6. Press **Yes, force push** to send the forced push, or **Cancel**.

**Cancel** or Escape at either question sends nothing, and the notice keeps its button.
The app never forces a push any other way.
If the branch or its remote branch moves while either confirmation is open, it is withdrawn, and
a notice says `The remote branch moved. Push again to see what a forced push does now.`

While another change of the repository runs, nothing opens by itself, and **Force push…** asks
nothing: a notice says "Wait for “<name>” to finish.", and the refused push's notice keeps its
button.
If a change starts while a confirmation is open, its button waits, with that reason, until it
ends.

## If something goes wrong

- `NAME has no upstream. Set one from its menu.`
  Set an upstream; see [Branches](branches.md).
- `NAME has no upstream. Choose where to push it.`
  Push from the branch's menu or the toolbar; the app asks where.
- `HEAD is detached (not on a branch), so there is no branch to push. Switch to a branch, or
  create one here, first.`
- `HEAD is detached (not on a branch), so there is no upstream to pull from. Switch to a branch
  first.`
- `The branch "NAME" has no commits yet, so there is nothing to push.`
- `A merge is in progress. Continue or abort it first.` (or rebase, cherry-pick, revert)
  A pull does not start while an operation is stopped; finish it from the conflict banner.
- `NAME is already ahead of FROM: there is nothing to pull.`
- `NAME cannot be pulled without switching to it: it and FROM have each got commits the other
  lacks. Switch to NAME, then pull.`
- `NAME is no longer the current branch, so it was not pulled. Pull again.`
- `Could not fetch NAME:` followed by the reason, or `Could not fetch NAME and NAME.`
  Open the notice for each remote's reason.
- `The forced push was refused: REMOTE/NAME is no longer at 1a2b3c4d5e, the commit you
  confirmed. Fetch, look at what changed, and decide again.`
- `The push changed since you confirmed it. Push again to see what it does now.`
- After the push refusal: `There is no copy of REMOTE/NAME to lease on: fetch first.`
  Fetch, then push again and press **Force push…**.
- `Pushed BRANCH to REMOTE, but could not make it the upstream.`
  The push went through; set the upstream yourself.
- `GitPerseus could not sign in to GitHub for this run. Connect again, or ask the organisation to
  allow GitPerseus.`
  See [GitHub](github.md).
- `GitHub refused the push: it changes a workflow file under .github/workflows, and the sign-in
  used lacks the workflow permission. If you are connected to GitHub in GitPerseus, connect again
  in the GitHub section of Settings, then push again.`
  A sign-in made before GitPerseus asked for that permission does not have it; a new one does.
  If you push with a token or password of your own, give it the `workflow` permission on GitHub.
- `The remote did not answer within 30 seconds.`
  A background fetch heard nothing from the remote for 30 seconds; it is tried again later.
- `The fetch did not finish within 5 minutes.`
  A background fetch was still running after 5 minutes; it is tried again later.

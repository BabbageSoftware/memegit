# Graph scope chips: design

Third of the owner's five design ideas (after the command palette with timing receipts, and
the undo timeline). The working-changes graph row with drag and ghost preview follows and
gets its own design.

## Intent

The commit graph shows every branch, remote branch and tag at once. In a repository with
many branches the person's own line of work is a few rows among hundreds. Three chips above
the graph choose what it shows:

- **All**: every branch, remote branch and tag. Today's graph, and the default.
- **Current branch**: only the history of what is checked out, and of its upstream.
- **Mine**: only commits the person authored.

Why: the two questions a person asks the graph most are "where is my branch against its
remote" and "what did I do lately". Both are answerable today only by reading past everyone
else's commits. One click should answer each, and switching must feel instant, because speed
is this product's point.

## Goals

- One click, or one palette action, changes what the graph shows; the graph redraws without
  a blank frame, as it does today when the commit limit changes.
- Every scope keeps the rule the owner set for the graph: it never reads a whole history. The
  commit limit (default 1,000, Settings) bounds the work of every scope.
- The graph always says truthfully what it is showing: the end line, the search count and the
  empty state name the scope.
- Nothing the app already does stops working in a narrower scope: a branch clicked in the
  branch list is still shown.

## Non-goals

- Remembering the scope across launches, or per repository on disk. A tab starts at All; the
  scope lasts as long as the tab is open.
- Other filters: by path, by another author, by date, first-parent only, hiding single
  branches.
- `.mailmap`, several identities for one person, or matching by name. Mine means: the
  commit's author e-mail equals `user.email`.
- Keeping one graph per scope in memory for instant flipping (see Approaches).

## Anti-goals

- A scope must never make the graph lie: no line between two commits that are not parent and
  child, no "your commits" that silently leaves some out without saying where it stopped.
- A click that does nothing. In a narrow scope, asking to see a commit outside it must show
  it, not fail silently.
- A slower graph. Every existing speed gate holds for All unchanged, and the new scopes pass
  the same gates.

## What the person sees

A row of three chips at the left of the bar above the graph, before the search field:

```
[ All ] [ Current branch ] [ Mine ]   [ Search messages, authors, ids          ]  3 of 12
```

- Exactly one chip is chosen. The chosen chip is marked by more than colour (a filled
  background and a heavier border), and is announced as checked.
- The chips are one radio group named "Commits shown": Tab reaches the chosen chip; Left, Right,
  Up and Down move and choose, as radio buttons do.
- Choosing a chip redraws the graph in that scope. The rows of the old graph stay on screen
  until the new graph covers the view (the existing behaviour for a new generation). The
  selected commit stays selected if the new graph holds it; otherwise the selection is
  dropped and the details panel returns to the working changes, as today.
- **Mine** is unavailable when Git has no `user.email` for this repository: the chip is
  disabled and its tooltip says "Set user.email in Git to see your commits."

### What each scope shows

- **All**: unchanged.
- **Current branch**: the commits reachable from `HEAD`, and from the upstream branch of the
  checked-out branch when one is configured. With both, the graph shows what is ahead and
  behind. Branch and tag labels still appear on any commit that has a row. The cases:
  - The upstream is whatever Git itself reports for the branch (`@{upstream}`), including a
    branch that tracks another local branch (`branch.<name>.remote = .`). The app's existing
    upstream lookup returns nothing for that case; this scope must not.
  - No upstream, an upstream that was deleted, a remote that does not exist, a detached
    `HEAD`: the history of `HEAD` alone.
  - During a rebase or a bisect `HEAD` is detached, so the scope shows `HEAD` alone until the
    operation ends; the scope does not read the operation in progress.
  - A branch with no commit yet: its upstream's history when one is configured and exists,
    otherwise an empty graph, as today.
- **Mine**: of the newest commits (as many as the commit limit) across all branches, those
  whose author e-mail equals `user.email`, compared without regard to case. A line joins two
  rows only when one is the parent of the other; commits by other people between two of the
  person's commits leave a gap, not a line. A row whose parent is the person's own but older
  than the limit keeps its line running off the bottom, as rows at the cut do today.

### Words

The end line under the last row, when the limit cut the history:

- All: "Showing the newest N commits. Change the limit in Settings." (unchanged)
- Current branch: "Showing the newest N commits of this branch. Change the limit in Settings."
- Mine: "Showing your commits among the newest N. Change the limit in Settings."

Mine with no rows: "None of the newest N commits are yours. Git knows you as <user.email>."
(when the history was not cut: "No commits here are yours. Git knows you as <user.email>.")

The search count names the scope when it is not All: "3 of 12 in this branch",
"3 of 12 in your commits"; the existing "in the newest N commits" wording stays for a cut
history in All. When the history was cut, a narrow scope's count says so too, in the words
of its end line: "3 of 12 in the newest N commits of this branch", "3 of 12 in your commits
among the newest N". The palette's heading over its commit results follows the same rule:
"Commits in this branch", "Your commits"; cut: "Commits in the newest N commits of this
branch", "Your commits among the newest N".

In every sentence above N is the commit limit the graph was built with, not the number of
rows. (In Mine the two differ.)

### Showing a commit outside the scope

Anything that asks the graph to show a commit (a branch or tag clicked in the branch list, a
palette action that reveals a commit) while the scope left it out: the scope changes to All
and the commit is shown. When its row is found a notice says "Showing all commits to show
this one."

The core says, for a commit that has no row, whether the scope is the reason:

- in Mine: the commit was walked and not shown (so All holds it, exactly);
- in Current branch: the commit is the target of a branch, remote branch or tag that the
  walk did not reach.

Only then does the scope change. (Known edge, accepted: in Current branch a tag that points
at something other than a commit counts as left out, so clicking it changes the scope to All
and shows nothing.) Everything else stays as today: a commit older than the
limit gets the existing notice and no scope change; a stash, or a commit that is in no
graph, does nothing. If All, once built, finds the commit older than its limit, the existing
"older than the loaded commits" notice is shown instead, and the scope stays All.

### Selection and position across a scope change

The selected commit stays selected when the new graph holds it, and the graph scrolls to
it. Otherwise the selection is dropped (as today) and the graph scrolls to the top. A
replaced graph in the same scope (a fetch, a new commit, a new limit) keeps the position as
today.

### Palette

Three view actions, which run no Git command and so show no command preview:
"Graph: show all commits", "Graph: show current branch", "Graph: show my commits". The action
for the scope already shown is disabled with the reason "Already shown."; "show my commits"
is disabled with the chip's reason when `user.email` is not set.

## How it works

- The scope is an input of the graph walk in the core, beside the commit limit. A scope
  change replaces the tab's graph with a new generation, exactly as a change of the commit
  limit does today; the interface already follows generations for rows, selection, search
  and reveal.
- **Current branch** changes only where the walk starts: `HEAD` and the upstream of the
  checked-out branch instead of every branch, remote branch and tag. Labels are still
  collected from all of them. Layout, rows and paging are untouched.
- **Mine** starts from the same tips as All and walks the same commits in the same order, up
  to the same limit, but only a commit whose author matches gets a row. A row's lines go
  only to those of its parents whose author also matches. Commits that are walked and not
  shown count toward the limit: the limit bounds the work, so Mine can never read more
  history than All does. Three consequences the builder must keep:
  - The order of rows is the order All would give them. The walk that sorts everything at
    the end (used when clocks are out of order) sorts every walked commit and then gives
    rows to the matching ones; it must not drop the others first, or an ancestor could land
    above its descendant.
  - A walked commit that gets no row still counts as placed for the test that decides
    whether the sorted walk is needed, so Mine needs it exactly when All would.
  - "Cut at the limit" and "older than the limit" keep counting walked commits, as today.
    The number of commits searched stays the number of rows, which is why a narrow scope's
    search count names the scope and not a number.
- The person's e-mail is read from Git's configuration as Git reads it (all the usual
  scopes, the repository's own value winning) each time a graph starts, in any scope. It is
  an input of the walk, given by the caller, so a test or the bench can name any author. A
  change of the repository's own configuration already rebuilds the graph; a change of the
  global configuration is seen at the next rebuild.
- With a graph's length and its progress the core reports the scope it was built in, the
  commit limit it was built with, and the e-mail it used. The scope is reported when the new
  graph starts, not with its first rows: a Mine graph with few rows may report nothing else
  until it is complete, and the chip must not lag by a whole walk.
- The scope belongs to the tab, in the app's state beside the tab's graph, and lasts for the
  session. Every graph the app starts for the tab (the first, a refresh after a change, the
  sorted replacement, a new limit) is built in the tab's scope. The interface asks for a
  change with one command; "already in place" is judged against the scope last asked for,
  not the graph on screen, so All, Mine, All clicked quickly ends in All.
- Speed: the graph bench gains the two new scopes on the 100,000-commit fixture, held to the
  existing gates (first 2,000 rows under 150 ms where the scope has that many, complete
  under 1,500 ms, added memory under 25 MB). All's numbers must not move. The fixture's
  commits are by six authors and none is the machine's own identity, so the bench names one
  of the six for Mine; a Mine run with no rows measures nothing and does not count.

## Approaches

1. **Scope in the walk, one graph per tab, a new generation per change (chosen).** Smallest
   change: the walk gains one input; everything downstream (layout, paging, generations,
   selection, search) already handles a replaced graph. A change costs one walk bounded by
   the limit: a few milliseconds at the default 1,000, within the bench gates at 100,000.
2. **Dim instead of filter.** Keep the full graph and fade rows outside the scope. No core
   change for Mine, but it does not remove the noise the feature exists to remove, and
   Current branch would still need reachability from the core.
3. **One graph per scope, kept in memory.** Instant flipping, at up to three times the
   memory and with every graph command and event carrying a scope. The walk is fast enough
   that the cost buys nothing a person would notice.

For Mine specifically, rewriting lines to the nearest shown ancestor (as history
simplification does) was set aside: it changes the lane layout, the most speed-critical code
in the app, to draw lines that are not parent links. Gaps are the honest picture.

## Constraints

- macOS only, as the app is. No new dependency.
- The interface never predicts: the chosen chip follows the scope of the graph the core
  reports, not the click.
- Text that comes from a repository (the e-mail, a branch name in the notice) is shown
  through the existing one-line and direction-mark helpers.
- Never merge to `main` or push without the owner's yes.

## Left to the builder

- The exact visual treatment of a chip, within the existing colour tokens and without a new
  component library; whether the chips and the search field share one bar component.
- Where in the app's state the scope is kept and how the walk receives it.
- Test names, and which existing tests need the new input.

## Decided without the owner (delegated)

The owner asked for this feature by name and has left design details to the builder. These
are the calls made here; each is cheap to change:

- Current branch includes the upstream. (Without it the scope cannot show "behind".)
- Mine matches the author e-mail only, and counts walked commits toward the limit.
- Mine draws gaps, not rewritten lines.
- The scope is per tab and is not remembered across launches.
- Showing a commit the scope left out switches to All and says so once the commit is shown.

## Settled after the builder check

A second reader, asked to plan from this document, left two questions. Both were decided
here, without the owner, under the same delegation:

- **A commit the scope left out that All cannot show either** (older than All's limit): the
  scope still changes to All, and the existing "older than the loaded commits" notice says
  why the commit is not shown. Staying in the narrow scope would need a second, bounded walk
  only to decide whether to switch. Cost if wrong: one scope change the person did not need,
  undone with one click.
- **Current branch during a rebase or bisect**: `HEAD` alone; the scope does not follow the
  branch being rebuilt. The graph is truthful about what is checked out, and the full
  picture returns when the operation ends. Cost if wrong: the upstream line is missing for
  the length of a rebase; following the branch is a contained change to where the walk
  starts.

Facts the check established and this document now states: the upstream lookup's gap for a
branch tracking a local branch; what a walked-and-hidden commit means for row order, the
sorted walk and the limit; that N in the words is the limit, not the row count; that the
scope must be reported when a graph starts; where the selection and position go on a scope
change; that the bench must name an author.

## Settled by the review of the whole feature

- **A cut history is always said, in every scope.** The first wording had a narrow scope's
  search count name only the scope ("No matches in this branch"), which is false for a commit
  older than the limit and breaks this design's own anti-goal. The count and the palette's
  heading now carry the limit when the history was cut (see Words).
- **Every available chip asks.** A click or arrow on the chip that is still shown as chosen
  is sent to the core like any other; the core starts nothing for the scope last asked for.
  Without this, All, Mine, All clicked quickly ended in Mine: the second All landed on the
  chip still shown as chosen and was dropped. The palette's action for the scope shown stays
  disabled ("Already shown.").
- **Left as it is, known:** a `user.email` set in the global configuration is seen when the
  tab's graph is next rebuilt (a commit, a fetch, a checkout, a scope change), not at once;
  a branch whose `merge` value is a short name, or that has two `merge` values, may show an
  upstream where Git reports none or another.
- **Known and open after the fix wave:** when a commit is selected and Mine is chosen in a
  repository with none of the person's commits among those walked, the sentence that says so
  is shown but is not announced to a screen reader (dropping the selection clears the
  announcement). With nothing selected it is announced.

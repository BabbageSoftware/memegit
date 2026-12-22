# Undo timeline — design

Date: 2026-12-22. Builds on `2026-12-21-memegit-design.md` (phase 1) and
`2026-12-22-palette-and-receipts-design.md`. Second of the owner's five design ideas.
The owner left the design calls to the designer ("do whatever you think is good or
recommended") and approved this design on 2026-12-22 ("looks good - proceed"). A builder
check then found thirteen ways the first draft could lose work, each verified against
Git 2.54; the sections below are the settled version, and "Settled after the builder
check" lists what changed. Every call made without asking is listed at the end.

## Intent

Git clients make people afraid: a wrong click on Discard, Reset or Delete is final, and
the dialog says so ("This cannot be undone"). memegit already records every Git command
it runs. This design turns that record into a timeline of **steps** — one per thing the
person did — and lets the last step be put back with Cmd+Z.

It must not cost speed. The promise is "quick, and you can take it back", not "safe but
slower": the work done before each write to make it undoable is small and measured.

## Goals

- Each write the person starts in the app is one step in a per-repository timeline,
  with a plain title ("Discard 3 files", "Commit: fix typo").
- Cmd+Z shows what undoing the newest step will put back and which Git commands will
  run; Enter does it. The same is offered from the operation log panel and the palette.
- Undo covers the mistakes that hurt: discard, reset (all modes), commit and amend,
  stage and unstage (whole files and lines), branch create / rename / delete, switch,
  merge, rebase, cherry-pick, revert, pull, the stash actions, and conflict "take" and
  "mark resolved".
- **Undo never loses work.** Before changing anything it checks that what it would
  overwrite is still what the step left. If not, it changes nothing and says what moved.
- A step that cannot be undone says so, with the reason, before and after.
- Confirmations stop saying "This cannot be undone" when it can.
- The stage gate (under 100 ms) and every other phase-1 gate still pass; the work added
  to a staging step is at most 10 ms on the 50,000-file fixture.

## Non-goals

- Redo (undoing an undo). Each undo is confirmed first, and its commands are in the log.
- Keeping the timeline across an app restart, or after the repository's tab is closed.
- Undoing what was not done in the app (the terminal panel, other tools). Such changes
  are noticed by the checks and make undo refuse; they are never steps.
- Undoing push, fetch, clone, init, or a save in the conflict editor (`file_write`;
  the editor has its own undo).
- Undoing a step other than the newest one that can be undone (no picking from the
  middle).
- Returning to the middle of a stopped merge or rebase after it was continued, skipped
  or aborted.
- Undoing "apply stash" or "pop stash" made on top of uncommitted changes, and any step
  that moves references while a merge or rebase is stopped (they are shown, with the
  reason).
- Repositories with a sparse checkout or a split index: steps are shown, none can be
  undone.
- Copying what Git itself overwrites among *ignored* files during a merge, switch or
  pull the person runs. (A hard reset is the exception: see below.)

## Anti-goals

- An undo that overwrites something the person changed after the step.
- An undo built on `git reset --hard`, `git clean`, `git checkout --force` or any forced
  command.
- A snapshot before every write that reads the whole working tree (`git stash create`),
  or anything that makes staging feel slower.
- A confirmation that promises undo when the step will not be undoable.
- A Cmd+Z that fires while the person is typing in a text field, the editor or the
  terminal.
- References in the repository's namespace, or anything of the app's in the repository
  outside one folder, `<git dir>/memegit/`, which Git ignores.
- An undo that puts file content back through Git's filters (line endings, LFS, clean
  filters), so that the bytes that come back are not the bytes that were there.
- An undo that moves a branch other than the one the step moved.

## Constraints

- All standing rules of phase 1 and of the palette design hold: the core decides, the
  interface re-reads and does not predict; bindings are generated; integers on the
  bridge are `u32`/`i64`/`f32`; interface calls report every rejection; text from a
  repository is shown through `visibleText`/`oneLine`; platform code only under
  `crates/core/src/platform/`; no new dependency without need.
- Every Git command still goes through `GitRunner` and is logged. Undo's commands too.
- Every write variant has a preview template checked against the logged command
  (`crates/core/tests/preview.rs`). Undo's commands are write variants like any other.
- Facts about today's code are in `.superpowers/sdd/recon-undo-timeline.md` (not
  committed): the operation log is one in-memory list of 500 commands for all
  repositories, an entry has no repository and no notion of "which action"; there is no
  single place that knows which write method is running; the app writes nothing into
  `.git` today and never copies the index; Cmd+Z is bound today only inside the editor.

## Approaches

**A. Steps with a small "before" record, undone by safe Git commands (chosen).** The
core wraps every write method in a step. Before the write it records only what that
kind of write can change: the values of the references involved, a copy of the index
file when the staging area will change, and a copy of the content of the files the write
will overwrite or delete (only those files). Undo runs the inverse with operations that refuse to overwrite work (`update-ref`
with the expected old value, `reset --keep`, `switch --no-overwrite-ignore`, and the
app writing saved bytes back to checked paths), after comparing the present state with
what the step left.
Cost is proportional to what the write touches. It covers discard and hard reset, which
is where undo matters most.

**B. Reflog only.** Undo = move references back using Git's reflog. No snapshot cost at
all. But it cannot put back the staging area, discarded changes, deleted untracked files
or a dropped stash's place, and those are the painful cases. Rejected: it would be an
undo that does not work when it is needed.

**C. A full snapshot before every write** (`git stash create` plus untracked files).
Simple and complete, but its cost grows with the working tree: hundreds of milliseconds
on the 50,000-file fixture, on every stage click. Rejected: it breaks the product's one
promise.

## The step

A **step** is one call of a write method of `RepoWriter`, from start to end, in one
repository. The core owns steps; the interface shows them.

A step holds: its number (per repository, rising), its kind, its title, when it started
and how long it took, whether it succeeded, which operation-log entries belong to it,
its undo state, and — not sent to the interface — its "before" and "after" records.

Each repository keeps its newest **30** steps, in memory. Older steps fall off the end.
Closing the tab drops the repository's steps. Nothing survives a restart.

### Kinds and titles

The core makes the title (one source for the panel, the dialog and the palette). Paths
and names are shown as they are; the interface passes titles through `oneLine`.

| Kind | Title | Undo puts back |
|---|---|---|
| stage, unstage | `Stage src/a.ts`, `Stage 3 files`, `Unstage …` | the staging area |
| stage lines, unstage lines | `Stage lines in src/a.ts` | the staging area |
| commit | `Commit: <summary>` | the branch to the commit before; the changes stay staged; the message returns to the commit box if it is empty |
| amend | `Amend: <summary>` | the branch to the commit that was amended |
| create branch | `Create branch feat` | deletes it (and switches back, if it switched) |
| switch, check out | `Switch to feat`, `Check out a1b2c3d` | where HEAD was |
| rename branch | `Rename feat to feature` | the old name |
| delete branch | `Delete branch feat` | the branch at its commit, with all its `branch.<name>.*` settings (its reflog is not restored; the dialog says so) |
| merge, pull | `Merge feat into main`, `Pull main` | the branch to where it was |
| rebase | `Rebase feat onto main` | the branch to where it was, and every other local branch the rebase moved (`rebase.updateRefs`) |
| cherry-pick, revert | `Cherry-pick a1b2c3d`, `Revert a1b2c3d` | the branch to where it was |
| reset | `Reset main to a1b2c3d (soft)` / `(mixed)` / `(hard)` | the branch, the staging area, and for hard the uncommitted changes |
| discard | `Discard src/a.ts`, `Discard 3 files` | the files' content (also untracked files and folders) and the staging area |
| stash | `Stash changes` | the changes back in the working tree, the stash entry gone |
| apply stash, pop stash | `Apply stash`, `Pop stash` | the files as they were; for pop, the stash entry back. Only when there were no uncommitted changes before the step |
| drop stash | `Drop stash` | the stash entry (as the newest entry) |
| take ours / theirs / deletion | `Take ours: src/a.ts` | the file with its conflict, and the staging area |
| mark resolved | `Mark resolved: src/a.ts` | the staging area |
| continue, skip, abort | belong to the step of the operation they finish (below) | — |
| fetch | `Fetch` | nothing to undo |
| push | `Push main` | cannot be undone |
| undo | `Undo: <title of the step>` | cannot be undone |

Reads that take a write turn (`push_target`) and `file_write` are not steps.

### An operation that stops

Merge, rebase, cherry-pick, revert and pull can stop on a conflict. The step that
started the operation stays **open** until the operation ends. `continue`, `skip` and
`abort` are not steps of their own: their commands are added to the open step.

- While it is open, nothing below it can be undone. Cmd+Z says: "A rebase is in
  progress. Abort it to go back to where it started, or finish it." Steps made during
  the operation (take ours, mark resolved, stage) are ordinary steps and can be undone
  in order while it is open.
- When the operation finishes, the open step closes and can be undone as a whole (the
  branch goes back to where it was before the operation started). The steps made during
  it can no longer be undone ("part of the finished rebase").
- When it is aborted, the open step closes with "aborted: nothing to undo", and the
  steps made during it likewise.

After every write the core reads again whether an operation is in progress; that, not
the name of the method, decides the above. So:

- While an operation is stopped, only the stage family, take and mark resolved make
  steps that can be undone. Any other write then (commit, reset, switch, discard, stash,
  branch changes) is a step that "cannot be undone: made while a rebase was in
  progress", and `undo_cover` answers no for it, so its confirmation says so first.
- If such a write ends the operation, the open step closes: as finished when the write
  was a commit (the commit box concluding a merge), otherwise as "ended by <title>:
  cannot be undone".
- `continue`, `skip` and `abort` for an operation that has no open step (started in the
  terminal, or before the app was restarted) are steps of their own, "cannot be undone:
  the rebase was not started here".

### Undo states

- **Can be undone.**
- **Undone.**
- **Cannot be undone**, with one reason: left this machine (push) · nothing to undo
  (fetch; a step that failed and changed nothing; an aborted operation) · an undo
  cannot be undone · part of a finished operation · in progress · too large to keep a
  copy · older than the newest 30 · made while an operation was in progress · there were
  uncommitted changes · the data is gone (Git removed it) · not supported here (sparse
  checkout, split index).
- **Partly undone**, when an undo stopped half-way (below).

Which step Cmd+Z means: the newest step that can be undone, looking downwards from the
top and passing over steps that are undone or cannot be undone — except that it stops
at a **push** ("everything before the push is published; undo stops here") and at an
**open** operation. Stopping at a push is deliberate: undoing a commit that the app
itself just published would rewrite shared history.

## What a step records, and what it costs

Before the write, by kind:

- **References:** HEAD (branch name or detached id), the current branch's commit, and
  the references the arguments name (the branch being deleted or renamed, with its
  whole `branch.<name>.*` configuration section; `refs/stash` for stash kinds). For
  rebase and pull, every local branch (`rebase.updateRefs` can move any of them). Read
  in-process. No other write records all references.
- **The index file**, copied, for the kinds whose undo puts the staging area back:
  stage family, reset mixed and hard, discard, apply and pop stash, take, mark resolved.
  A second copy is taken after the write, for the check below (consecutive steps may
  share one file when nothing changed in between).
- **Content**, for the kinds that overwrite or delete uncommitted work. The set of
  paths is everything the write can destroy:
  - discard: the paths being discarded, untracked and ignored ones included, every file
    under a discarded folder;
  - reset hard: tracked paths with uncommitted changes, staged new files, and every
    untracked or ignored file on disk that is at a path of the target commit, lies
    under such a path, or is a folder where the target has a file (Git overwrites or
    deletes all of these without asking);
  - take: the one file.
  Each file is saved **as its bytes on disk, with no filter applied** (a symbolic link
  as its target text, with its kind; the executable bit is recorded), into the
  repository's object store as unreachable objects: the place Git would put it, no
  reference. The step keeps, per path, whether it existed, its kind, and the id.

After the write: the same references again; whether an operation is now stopped; and
for every path the step wrote, deleted or created, what is there now (absent, or the
hash of its bytes), so the check can tell whether it changed later.

**Where the copies live.** Index copies go to `<git dir>/memegit/undo/` (the git
directory of the worktree, where its index is). It must be on the repository's volume:
there a copy is a clone and costs nothing on APFS, and the app's cache folder is often
on another disk. The folder is emptied when the repository is opened, when its tab
closes, and a copy is deleted when its step falls off the end. Nothing else of the
app's is in `.git`.

**Keeping the data alive.** Fresh content copies are safe from Git's garbage collection
for two weeks. Old objects that a step makes unreachable (a dropped stash, the commits
of a force-deleted branch) are not: an automatic gc may remove them at once. So:
- while a repository's timeline holds a step that depends on such objects, the app's
  own Git commands in that repository run with automatic gc and maintenance off (set
  through the environment, not the command line, so commands and their previews do not
  change); the step's log shows one line saying so;
- `undo_plan` checks that every object it needs still exists. If a gc started outside
  the app removed one, the step is "cannot be undone: the data is gone".

**Limits.**
- Content is copied only up to **256 MB** in total for one step. Above that the write
  proceeds without a copy and the step is "too large to keep a copy".
- Sparse checkout (`core.sparseCheckout`) or a split index (`core.splitIndex`, a
  `sharedindex` file): steps are recorded and shown, none can be undone, and
  `undo_cover` answers no.
- Changes inside a submodule are not copied (as in phase 1, the app does not look
  inside submodules).

**Speed budget** (new bench gates, on `target/fixtures/tree`, 50,000 files):
- what a stage step adds before and after `git add`: median at most **10 ms**;
- the content copy for discarding one modified file: at most **150 ms**;
- the core's part of undoing a stage step: at most **150 ms**.
`scripts/measure-stage.sh` must still report under 100 ms.

## Undo

Two calls. `undo_plan(repository)` finds the step Cmd+Z means, runs the checks, and
answers with: the step's title; one to four plain lines saying what will be put back;
the exact Git commands (filled-in templates, composed by the core) and the in-process
actions in words; or the reason it cannot be done. It changes nothing.
`undo_run(repository, step)` takes the write turn, runs the checks again, and does it.
The undo is itself a step of kind undo; the step it undid becomes "undone". Afterwards
the core emits the usual change events and the interface re-reads.

### The checks (all before anything changes)

- **HEAD:** HEAD is what the step left (the same branch, or the same detached commit).
  Otherwise: "You are on feat now; this step was made on main."
- **References:** every reference the undo will move or delete still has the value the
  step left. Otherwise: "main has moved since this step (it was a1b2c3d, it is now
  d4e5f6a)."
- **Staging area** (when the undo puts it back): the index's entries (path, stage, mode,
  object id) equal those of the copy taken after the step. File times and index
  extensions are ignored, so a refresh by `git status` does not count as a change.
  Otherwise: "The staging area changed after this step."
- **Files:** every path the undo will write or remove is still as the step left it.
  Otherwise the undo names the files that changed and does nothing.
- **Nothing in the way:** when the undo moves the working tree to another commit
  (`reset --keep`, `switch`), no file it would create exists on disk as an untracked or
  ignored file. Git would overwrite an ignored file there without a word. The undo
  names the files and does nothing.
- **Published:** for kinds that made commits (commit, amend, cherry-pick, revert,
  rebase, a merge that made a merge commit), the commits are not already contained in
  the branch's upstream tracking branch. Otherwise: "This is already on origin/main."
- **The data exists:** every saved object and index copy the undo needs is there.
- No operation is in progress (unless the step being undone was made during it).

### How each kind is undone

Only these operations; each is safe by itself as well as by the checks.

- **Moving a branch without touching files** (commit, amend, reset soft, and the other
  branches a rebase moved): `git update-ref -m <reason> <full reference> <before>
  <after>`. Git refuses if the reference is not at `<after>`, so nothing else can be
  moved by mistake. With a detached HEAD the reference is `HEAD` with `--no-deref`.
  First commit of a repository: `git update-ref -d <branch> <after>`.
- **Moving a branch and its files** (merge, pull, rebase, cherry-pick, revert, when
  finished): `git reset --keep <before>`. `--keep` refuses if a file with uncommitted
  changes would be touched.
- **The staging area:** the saved index file is put in place through Git's own lock
  (`index.lock`, then rename). In-process; logged as a line in the step.
- **Content:** the app writes the saved bytes back itself (kind and executable bit
  restored, symbolic links recreated) and removes the files and folders the step
  created. In-process; logged as one line naming the count. No Git command and no
  filter is involved, so the bytes are the ones that were there.
- **Reset mixed:** the branch, then the staging area.
- **Reset hard:** `git reset --keep <before>`, then the staging area, then the content.
- **Switch, check out:** `git switch --no-overwrite-ignore <branch>` or with
  `--detach <id>` (no force).
- **Create branch:** switch back if it switched, then `git branch -D <name>` — allowed
  here because the branch still points at the commit it was created on (reference
  check), so nothing becomes unreachable.
- **Rename:** `git branch --move <new> <old>`.
- **Delete branch:** `git branch <name> <id>`, then its configuration section.
- **Discard, take:** the content, then the staging area.
- **Stash:** `git stash pop --index` of that entry, after checking that the paths the
  stash holds are as the step left them: tracked ones unchanged, untracked ones absent
  (otherwise Git applies half and stops).
- **Apply, pop** (only when the tree was clean before): the staging area, then
  `git restore --worktree` from the index for the tracked files the step changed
  (literal file paths, never a folder or a pattern), then removal of the files it
  created. For pop, `git stash store` of the entry — only if the entry is in fact gone
  (a pop that conflicts keeps it).
- **Drop:** `git stash store` with its message.

### When an undo stops half-way

All checks run first, so this is rare (a lock held by another Git process, a full disk).
Before its first action the undo writes to the step's log the ids of the saved content
and the path of the index copy, so nothing is ever only in memory. If an action fails
after an earlier one succeeded, the step becomes **partly undone**: it keeps its data,
is not dropped by the 30-step limit, and Cmd+Z offers "Finish undo: <title>" with the
remaining actions and their checks. Nothing below it can be undone until it is finished.

Each new command gets a preview key and template; the plan's command lines are those
templates filled in. The test that compares templates with the logged commands covers
them.

## Where steps come from in the core

`RepoWriter` gains one wrapper that every public write method goes through: it knows the
kind, builds the title from the arguments, takes the "before" record that the kind
needs, runs the method's body, takes the "after" record, and files the step. A test
fails when a public write method of `src/write/` is neither wrapped nor on a short
"not a step" list (today: `push_target`, `file_write`), as the preview test does.

An operation-log entry gains two fields: the repository it ran in (or none: clone, the
login-shell lookup) and its step (or none). An entry is also marked when it is the
step's **main command**: the first command of the step that matches one of the kind's
preview templates.

New on the bridge: the list of a repository's steps; an event when it changes;
`undo_plan`; `undo_run`; and, for the two confirmations that need it before the write,
`undo_cover` for a discard of given paths and for a hard reset to a given commit,
answering whether the step will be undoable and, if not, why (too large, with the size;
an operation in progress; not supported here). It sizes the same set of paths the write
will copy.

## What the person sees

### Cmd+Z

App-wide, in the active repository. It acts only when no layer is open (dialog, menu,
palette), focus is not in a text field, the editor or the terminal, no text composition
is active, and the key is not a repeat. Cmd+Shift+Z does nothing. In text fields and
editors Cmd+Z keeps its usual meaning.

It opens one dialog:

```
Undo: Discard 3 files

  Puts back the content of 3 files:
    src/a.ts, src/b.ts, notes.txt
  Puts the staging area back as it was.

  memegit writes the saved content of 3 files back
  memegit puts the saved staging area in place

                                             [ Cancel ]  [ Undo ]
```

Focus starts on Undo, so Cmd+Z then Enter undoes. Long path lists are cut after five
with "and 12 more". When the step cannot be undone, the same dialog shows the reason
and has only Close. When there is no step: "Nothing to undo in this repository."

The palette gets one action in Actions, `Undo: <title>…`, disabled with the reason when
nothing can be undone. Its preview is the first command of the plan.

### The operation log panel

The panel becomes the timeline of the **active repository**: step rows, newest first,
each with its title, time, total duration and state. The newest step that can be undone
carries an **Undo** button (it opens the same dialog); steps below it show why they
cannot be undone yet ("undo the step above first") or at all. An undone step is shown
struck through with "undone". A step row opens to show its commands, drawn as today.
Commands that belong to no step (helper reads, clone, the login-shell lookup) stay as
plain rows in time order. With no repository open the panel shows those plain rows only.

### The receipt

The status bar's receipt now shows the main command of the newest step of the
**active repository**, with the step's whole duration, and opens that step in the
panel. A fetch that ends in another tab no longer appears beside this tab's branch, and
helper commands no longer replace the command the person ran. Before the first step in
a repository the receipt is empty.

### Confirmations

The dialog's fixed line "This cannot be undone." becomes a parameter:

- Discard, reset hard: "You can undo this with ⌘Z." when `undo_cover` says yes;
  otherwise "This cannot be undone:" with its reason ("the changes are too large to
  keep a copy (312 MB)", "a rebase is in progress", …).
- Delete branch (also forced), drop stash: "You can undo this with ⌘Z."
- Abort, skip, closing a tab with a running terminal, and everything else: unchanged.

They stay confirmations and stay marked as dangerous: undo is a net, not a licence.

### After undoing a commit

When the commit box is empty, the undone commit's message is placed in it.

## Accessibility

The undo dialog is a labelled dialog with focus on its default button; its lines are
text, its commands a labelled list. The Undo button in the panel names its step
("Undo: Discard 3 files"). A step's state is text, not colour alone. The result of an
undo is announced through the existing notices ("Undone: Discard 3 files").

## Testing

- Core, against real repositories made in tests, one test per kind: do the step, undo
  it, and compare references, index entries and file content with the state before the
  step. For each check, one test where the state moved after the step: the undo refuses
  and changes nothing (compare everything again).
- Untracked files and folders, ignored files, a deleted file, a symlink, an executable
  bit, a file with CRLF under `core.autocrlf`, and a path with spaces and non-ASCII
  characters, through discard and its undo.
- The first commit of a repository; amend; a detached HEAD; a branch with an upstream;
  a merge that fast-forwards and one that makes a merge commit; a rebase that stops and
  is continued, and one that is aborted; a stash with untracked files; pop that
  conflicts.
- The 30-step limit, the 256 MB limit (with a small limit injected), a split index, a
  sparse checkout, a linked worktree.
- One test for each loss the builder check found (its T1–T17), named after it: HEAD
  moved to another branch after a commit; an ignored file where `reset --keep` or
  `switch` would write; a hard reset over untracked and ignored files and over an
  untracked folder; LF content under `core.autocrlf=true`, a clean filter that strips
  content, a symbolic link; a file named `a*` beside `a` and `ab`; a pop that conflicts;
  `rebase.updateRefs`; undo of "stash" with a colliding untracked file; a branch with
  extra `branch.<name>.*` settings; an old stash dropped and then removed by
  `git gc --prune=now`; an undo whose second action fails, then "Finish undo".
- Writes made while an operation is stopped; `continue` for a rebase the app did not
  start.
- Every public write method is wrapped or on the "not a step" list.
- Preview templates for undo's commands against the logged commands.
- Interface: the dialog from a plan and from a refusal; Cmd+Z ignored in a text field,
  the editor, the terminal, under a layer, during composition, on repeat; the panel's
  rows and states; the receipt per repository; the confirmations' two sentences; the
  commit message returning.
- Bench gates above; all phase-1 gates.
- `docs/smoke/milestone-8.md` for what only a window can show: Cmd+Z outside and inside
  text fields in the real WebView (the system's Edit menu must not swallow it outside
  text fields; if it does, the menu's Undo item is routed to the same handler), the
  panel, VoiceOver.

## Left to the builder

- How the content copy is made, as long as it holds every file the operation can
  overwrite or delete, as raw bytes, costs in proportion to those files plus at most one
  pass over the index and the target tree, and writes nothing but unreachable objects.
- Whether consecutive steps share one index copy (the "after" of one is the "before" of
  the next) when nothing changed between them.
- The layout of step rows within the existing tokens and the panel's current height.
- The names of types, commands and files, following the code's conventions.
- How steps are split into plan tasks. Natural seams: steps and the log's new fields;
  the reference kinds; the index and content kinds; the panel and receipt; Cmd+Z, the
  dialog, the palette action and the confirmations.

## Settled after the builder check

1. **Content comes back as bytes, written by the app.** Not through `git restore`:
   filters do not round-trip (`core.autocrlf`, lossy clean filters, symbolic links),
   patterns in file names match other files, and `restore --source` deletes tracked
   files missing from the source.
2. **An undo that stops half-way is "partly undone" and can be finished**; the ids it
   depends on are logged before its first action.
3. **Operations the app did not start, and writes while one is stopped,** are steps
   that cannot be undone, as described under "An operation that stops".
4. **Index copies live in `<git dir>/memegit/undo/`,** on the repository's volume. The
   earlier rule "nothing of the app's in `.git`" gave way: across volumes every stage
   click would copy the whole index twice.
5. **Automatic gc is held off for the app's own commands** while a step depends on old
   unreachable objects, and `undo_plan` checks the objects exist. A gc run from outside
   can still remove them; then the step says so.
6. **Undo checks HEAD and moves branches with `update-ref` and the expected old
   value,** so it can never move the branch the person switched to afterwards.
7. **Undo refuses when a file it would create exists as untracked or ignored**; switch
   uses `--no-overwrite-ignore`.
8. **A hard reset's copy set includes the untracked and ignored files Git would
   overwrite or delete,** and `undo_cover` sizes the same set.
9. **Undoing a pop stores the stash again only if it is gone.**
10. **Rebase and pull record every local branch.**
11. **Undoing "stash" checks the stash's paths first.**
12. **Apply and pop are undoable only from a clean tree.** With uncommitted changes
    underneath, a merge with renames can change files outside any set that could be
    copied beforehand.
13. **Delete branch records the whole `branch.<name>.*` section**; its reflog is lost
    and the dialog says so.
14. **Sparse checkouts join split indexes as "not supported here".**

## Calls made without asking

1. Undo covers destructive steps (discard, reset hard) by copying the content of the
   affected files first, not only references and the index. Without it undo would miss
   the cases it is wanted for.
2. No redo. Every undo is confirmed with a preview instead.
3. The timeline lives in memory, 30 steps per repository, and ends with the tab.
4. Undo stops at a push made in the app, and refuses to undo commits already on the
   upstream branch.
5. Undo refuses whenever something it would overwrite changed after the step. It never
   offers "undo anyway".
6. An operation that stops on a conflict is one step from start to finish.
7. The operation log panel shows the active repository's steps instead of one list of
   commands for all repositories; the receipt follows the active repository and shows
   the step's main command (this settles two limits noted in the palette's final review).
8. Confirmations for discard, reset hard, delete branch and drop stash say they can be
   undone, when they can; they remain confirmations.
9. Content larger than 256 MB in one step is not copied; the confirmation says so
   before the write.
9a. The app keeps one folder of its own in the repository's git directory
   (`memegit/undo/`), and turns Git's automatic gc off for its own commands while a
   step needs old unreachable objects.
10. Fetch is a step with nothing to undo; conflict-editor saves are not steps.
11. Carried from the palette plan: a branch whose upstream is a local branch counts as
    having an upstream configured (`upstream_configured` from `branch.<name>.remote` and
    `.merge` both being set); the core test covers it.

## Settled after the pre-flight check of the plan

A check of the plan against this design and the code, on 2026-12-22, found points this
design left open or worded loosely. They are settled here, without asking, in the
direction of never losing work.

1. **An operation that ended outside the app.** When a merge or rebase that stopped in
   the app is finished or aborted by another program (the terminal panel included), its
   open step closes as "ended by another program: cannot be undone" the next time the app
   writes. A `continue`, `skip` or `abort` pressed after that does not join it. Without
   this, undo could have taken commits made in the terminal off the branch.
2. **Published.** "Already contained in the branch's upstream" is decided against what
   the step made: undo is refused when the upstream reaches the step's result now and did
   not when the step ended. A pull or merge that only fast-forwards made nothing, so it is
   never refused as published.
3. **A promise the confirmation made is kept.** If a discard or hard reset was confirmed
   under "You can undo this with ⌘Z." and the copy can no longer be kept when the write
   starts (the files grew past the limit, or the copy fails), the write is refused and
   nothing changes. Asked again, the confirmation says it cannot be undone.
4. **Undo never writes or deletes through a symbolic link.** A folder that became a link
   after the step is something in the way; the undo refuses.
5. **Staging steps do not hold automatic gc off.** Holding it for every stage would hold
   it nearly always. Instead the undo of a staging step first checks that every object its
   saved staging area names still exists, and answers "the saved data is gone" if not.
   Cost: unstaging a file that was staged more than two weeks ago cannot be undone if Git's
   housekeeping ran in between.
6. **Undo commands are shown with secrets hidden**, exactly as the operation log hides
   them.

## Settled while building

Decisions made during the build, after reviews found cases the design did not cover.

1. **The index keeps its time across an undo.** An undo that puts the saved staging area back gives the index file the modification time Git gave the original. Git re-reads a file only when its index entry is not older than the index, so an index put back with a new time made Git trust entries it should have checked again: an edit of the same size made in the second Git wrote the index disappeared from `git status` until the file changed again.
2. **A hard reset is refused when a folder with files stands where a tracked file was.** If a path that is a file in the index or in HEAD's commit is a folder on disk holding at least one file or link, Git's hard reset would delete those files. memegit refuses the reset before Git runs, names the path, and says to move the files away first, the same way discard refuses that shape. It does not try to save and restore them: that route failed for nested folders, for repositories with line-ending conversion or filters, and when the target commit lacks the file. An untracked folder where only the target commit has a file is still copied and brought back by undo.
3. **Undo of a hard reset keeps a deletion.** A tracked file the person had deleted before the reset, which `git reset --keep` writes again during the undo, is removed again, and only when it holds exactly what Git wrote (compared through Git's own conversion where line endings or filters apply).
4. **Undo of a hard reset refuses a file in a folder the reset made.** If the reset replaced an untracked file by a folder and the person later put a file inside that folder, undo refuses before changing anything and names the file. If the file appears while the undo runs, the undo stops half-way and can be finished once the file is moved.
5. **Enter on a focused Cancel cancels the undo dialog.** Elsewhere in the dialog Enter runs the undo, once.
6. **A failed step whose main command succeeded says "failed"**, not "exit 0", in the receipt.
7. **Each writer keeps its copies in a folder of its own.** The undo folder holds one folder per writer, named after its process and a random part. A writer that starts removes only folders of processes that are gone; one that ends removes only its own. A second tab or a second memegit on the same repository therefore never empties another writer's copies.
8. **Copies are limited by file count as well as by size.** Content of more than 5,000 files is not copied (`TooManyFiles`), so the confirmation says the change cannot be undone, as it does for more than 256 MB. A discard that grows past either limit after the promise was given is refused and changes nothing.
9. **A partly undone step is finished after the work done since, and no push hides it.** Cmd+Z acts on the newest step that can be undone or finished. Work done after an undo stopped half-way is undone first, newest first; then Cmd+Z offers the finish, whose guards, captured before that work, pass again once it is undone. A step that blocks (a push, an open operation) still hides the steps that can be undone below it, except a partly undone one: then Cmd+Z offers its finish, which only completes work already half done and checks every action. An undo stops half-way only when an action after the first, or a first action that had already changed something, fails; a first action that changed nothing leaves the step undoable from the start.
10. **An operation that ended outside the app is noticed when the timeline is read.** Reading the steps or the undo plan closes an open operation that Git no longer shows, unless a write holds the turn: that write's own command may be what ends it.

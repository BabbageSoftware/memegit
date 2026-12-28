# Commands

The interface can call 165 commands. This page lists each of them, grouped by what it is for. The
count is the length of the `collect_commands!` list in `specta_builder` (`src-tauri/src/lib.rs`).
It equals the number of functions under `src-tauri/src/` with the `#[tauri::command]` attribute
and the number of entries in the `commands` object of the generated `src/ipc/bindings.ts`. The
three lists name the same 165 commands.

Events are listed on [events.md](events.md), the settings file on [settings.md](settings.md), the
Git configuration keys on [git-config.md](git-config.md). The other reference pages are listed on
[index.md](index.md).

## Contents

- [How to read this page](#how-to-read-this-page)
- [Shared rules](#shared-rules)
- [Repository and tabs](#repository-and-tabs) (8)
- [Reading](#reading) (12)
- [The graph](#the-graph) (9)
- [Working changes and the index](#working-changes-and-the-index) (5)
- [Commits and history](#commits-and-history) (8)
- [Branches and tags](#branches-and-tags) (10)
- [Stashes](#stashes) (4)
- [Merging, rebase and conflicts](#merging-rebase-and-conflicts) (17)
- [Remotes and sync](#remotes-and-sync) (23)
- [GitHub](#github) (20)
- [Pull requests](#pull-requests) (10)
- [Worktrees](#worktrees) (5)
- [Git flow](#git-flow) (5)
- [Undo steps](#undo-steps) (5)
- [Terminal](#terminal) (5)
- [Settings and misc](#settings-and-misc) (16)
- [Measurement](#measurement) (2)

## How to read this page

**Name.** The interface calls `commands.<name>(…)` from `src/ipc/bindings.ts`. The tables give
that camel-case name. Each invokes the Rust command whose name is the same in snake case
(`branchCreate` invokes `branch_create`). Two arguments are renamed in the bindings: the `new`
argument of `branchRename` and `remoteRename` is `_new` in TypeScript and is sent as `new`.

**Arguments.** `id` is a `RepoId`, the handle of an open tab. `opId` is a `string`. An argument
shown without a type is a `string`. `?` after an argument marks a type that is `T | null` in the
bindings. A type that has `_Serialize` and `_Deserialize` forms in the bindings is named here
without the suffix: the bindings' union type of that name. `githubOwners` is the one command whose
`id` is not a `RepoId` (see [GitHub](#github)).

**Kind.** One of:

- `read`: takes no write turn and changes nothing in a repository, except the leftover folder
  `status` may remove (see [Reading](#reading)).
- `step`: a write. It takes the repository's write turn (`RepoWriter`, see
  [writes.md](../architecture/writes.md)) and is filed as a step that undo can take back, subject
  to the checks on [undo.md](../architecture/undo.md).
- `step, no undo`: as `step`, but the step is filed as one that cannot be undone. The reason is
  given under the table.
- `turn`: a write that takes the write turn and files no step.
- `app`: changes the app's own state (the session, the settings file, memory), not a repository.
  `repoInitDialog` also creates a repository with `git init`, outside any write turn.
- `no turn`: a write with no repository and no write turn (`clone`).
- `GitHub`: sends a request to GitHub. Requests run outside every write turn
  ([github.md](../architecture/github.md)).

The interface sends its writes to an open repository through its own write gate. How it does so,
and which two writes have no gate because no tab exists for them yet, is on
[interface.md](../architecture/interface.md#writing-through-the-gate).

## Shared rules

**Errors.** A command resolves with its result or rejects with a `CoreError`: a `kind`
(`ErrorKind`), a `message` the interface shows as it is, an optional `detail` and an optional
`log_entry` ([layers.md](../architecture/layers.md#types-that-cross)).

**A closed or gone tab.** A command that looks repository `id` up (through `AppState::repo` or
`AppState::writer` in `src-tauri/src/state.rs`) refuses a closed tab with `That repository is no
longer open.` and a tab whose folder disappeared with `The folder PATH is missing. Close its tab, or
restore the folder and open it again.` Words in capitals in a quoted sentence on this page stand
for a value the code puts in.

**Cancelling.** A write with an `opId` argument can be stopped with `opCancel` while it waits for
the write turn or runs a Git command; it then fails as `Cancelled`
([writes.md](../architecture/writes.md#progress-and-cancelling)). A cancel after its last Git
command has nothing left to stop. A merge tool stopped after Git staged the file answers
`Resolved`.

- `opId?` (optional): the write runs as an operation only when an id is given
  (`AppState::run_as_op`). Without one it cannot be cancelled.
- `opId` (required): the network operations register the id first (`AppState::op_begin`) and pass
  its cancel token to the core.
- The id must be a UUID in its canonical 36-character form, in any letter case: otherwise `The
  operation id is not a UUID.` An id still running is refused with `An operation with this id is
  already running.`

**What a write reports.** The write commands of the index, history, remote, worktree, flow and
undo modules call `events::repo_changed` with the scopes they may have changed as soon as the core
returns, whether it succeeded or failed. That sends `RepoChanged` and, for a `Refs` scope, replaces
the tab's graph, whose progress follows as `GraphProgress`
([state-and-events.md](../architecture/state-and-events.md#from-a-change-on-disk-to-the-screen)).
The scopes are given per group below. A write that files a step leads to `StepsChanged`. A Git
command the runner logs leads to `OpLogAdded`.

These writes do not report their change themselves:

- `prCheckout`: neither the command nor the core calls `events::repo_changed`. The file watcher
  reports the fetch and the switch (changes under `refs/`, to `HEAD` and to `config` count as
  `Refs`) once the file system has been quiet for 100 ms (`QUIET`), or after 500 ms of continuous
  changes (`MAX_WAIT`).
- `undoDrop`: the repository's working files, index and references do not change; the drop
  deletes only that step's saved copies under `<git dir>/perseus/undo/`. The timeline change
  arrives as `StepsChanged`.
- `githubFork` that failed or was cancelled: the remote is added last, so nothing changed.
- `githubCreate` publishing an open repository that stops before its push: the remote added (and
  any upstream set) reaches the screen through the watcher, which counts `config` as `Refs`.
- `prMerge`, and `prCreate` without a push: nothing local changes.
- `clone` and `repoInitDialog`: neither calls `events::repo_changed`. Each opens the new repository
  in a new tab (`AppState::open`, `AppState::init`), which builds its own graph.

## Repository and tabs

`src-tauri/src/commands/repo.rs`, `read.rs`. The session, the tabs and the recent list live in
`AppState` ([state-and-events.md](../architecture/state-and-events.md#sessions-and-tabs)).

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `startupCheck` | | `null` | read | Succeeds when a Git of at least 2.35 was found at launch; otherwise the error of the lookup. |
| `repoOpenDialog` | | `RepoInfo` or `null` | app | Shows the native folder picker titled `Open Repository` and opens the repository in the chosen folder in a tab. `null` when the picker is cancelled. |
| `repoOpenRecent` | `index: number` | `RepoInfo` | app | Opens the `index`th entry of the recent list. |
| `repoInitDialog` | | `RepoInfo` or `null` | app | Shows the picker titled `Create Repository in Folder`, runs `git init` there and opens it. `null` when cancelled. |
| `repoClose` | `id` | `null` | app | Closes the tab. Its write queue, pull request facts and terminal are dropped. |
| `sessionRestore` | | `SessionState` | app | The open tabs with their HEADs, the active tab and the recent list. The first call of a run reopens the saved tabs. Answers carry a `seq`: apply one only if it is above the last applied. |
| `tabActivate` | `id` | `null` | app | Records which tab is active, so it is active again next launch. |
| `repoGone` | `id` | `boolean` | read | Whether the tab's folder has disappeared (or its saved folder could not be reached at launch). |

Opening a repository that is already open activates its tab instead, unless that tab is gone; then
the tab is replaced in its place under a new id. A tab opened or restored gets a watcher and a
graph, whose progress arrives as `GraphProgress`. `sessionRestore` sends `RepoGone` for a tab it
finds gone.

Refusals: `repoOpenRecent` refuses an index past the list with `That recent repository is no longer
listed.` A folder from a picker that is not a local path is refused with `The chosen folder is not a
local path.` `repoInitDialog` runs `git init` through `Repo::init`, before the repository has a tab
or a write queue, so it takes no write turn ([layers.md](../architecture/layers.md)). A failed
picker is `The folder dialog failed.` `repoClose` and `tabActivate` refuse an id that is not a tab
with `That repository is no longer open.`

## Reading

`src-tauri/src/commands/read.rs`. Each read runs on a blocking thread with its own `Repo` handle.
What each read asks of Git, caps and keeps is on [reads.md](../architecture/reads.md).

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `refsList` | `id` | `Refs` | read | HEAD, branches with their upstream counts, remote branches, tags, stashes, remotes and their cut addresses, worktrees and the git flow settings. |
| `status` | `id` | `Status` | read | Staged, unstaged and conflicted files and the operation in progress. |
| `commitDetails` | `id`, `oid` | `CommitDetails` | read | One commit's message, people, parents and files changed against its first parent. |
| `headOid` | `id` | `string` or `null` | read | The commit HEAD is at, as 40 hexadecimal digits; `null` when the branch has no commits yet. |
| `diffCommitFile` | `id`, `oid`, `path` | `FileDiff` | read | One file's diff in commit `oid` against its first parent. |
| `diffWorktreeFile` | `id`, `path`, `side: WorktreeSide` | `FileDiff` | read | One file's staged (HEAD to index) or unstaged (index to working tree) diff. |
| `forecast` | `id`, `kind: ForecastKind`, `rev` | `Forecast` | read | What a merge, rebase, cherry-pick, revert or reset of `rev` would do to the current branch, worked out without running Git. |
| `rebaseList` | `id`, `from: RebaseFrom` | `RebaseList` | read | The commits an interactive rebase from `from` would rewrite, for its dialog. |
| `rebaseStarts` | `id` | `RebaseStart[]` | read | The commits of the current branch an interactive rebase can start from, newest first. |
| `fileHistory` | `id`, `path`, `from?`, `skip: number`, `ask: number` | `HistoryPage` | read | One page (200 commits) of the history of `path`, newest first, renames followed (`git log --follow`), from commit `from` or HEAD, `skip` commits into the walk. |
| `blameFile` | `id`, `path`, `of: BlameOf`, `ask: number` | `BlameAnswer` | read | Which commit last changed each line of `path` in a commit's, the index's or the working tree's version (`git blame --incremental`), or why it is not blamed. |
| `readCancel` | `id`, `lane: ReadLane`, `ask: number` | `null` | read | Cancels the history or blame read of request `ask`, when it is still the one running in that lane. |

`status` coalesces calls: at most one runs per repository, and calls that arrive meanwhile share the
one run queued behind it (`StatusRuns`). For a repository that configures a filter driver it runs
`git status`. When no operation is in progress it may remove the app's leftover interactive-rebase
folder, the one file change a read makes ([reads.md](../architecture/reads.md#status)).

`fileHistory` and `blameFile` run Git through the app's runner (`src-tauri/src/commands/file_history.rs`),
unlogged, with prompts refused, no network and no program the repository names; each runs in a lane
of its own per repository, where a newer request cancels the older one. `ask` is the interface's
number for the request, which `readCancel` names
([reads.md](../architecture/reads.md#file-history-and-blame)).

Checks: `oid` must be a full 40-character commit id in lower-case hexadecimal: otherwise `"OID" is
not a full commit id.` (`parse_oid`). A `path` is checked by its text with `Repo::check_relative`
before anything is read: empty, absolute, a NUL byte, or a component that is empty, `.`, `..` or
`.git` is refused as `PathOutsideRepo` with `"PATH" is outside the repository.` `forecast` takes a
full reference name or a full commit id and uses the merge fast-forward setting held by the app
(`AppState::fast_forward`). `rebaseList` refuses a range of more than 200 commits (`MAX_COMMITS`:
`That is more than 200 commits. GitPerseus rebases up to 200 interactively.`), a merge in the range, a
detached HEAD, a commit not on the current branch (`That commit is not on the current branch.`) and
an operation in progress
([reads.md](../architecture/reads.md#the-other-reads)).

## The graph

`src-tauri/src/commands/read.rs`. The graph store is described on
[graph.md](../architecture/graph.md). Each answer carries the `generation` of the graph that gave
it; rows of an older generation are stale.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `graphRows` | `id`, `start: number`, `end: number` | `GraphPage` | read | Rows `start..end`, clamped to the rows known. At most 1,000 rows per answer (`MAX_PAGE_ROWS`); `capped` says more were asked for. |
| `graphLen` | `id` | `GraphLength` | read | How many rows are known, whether the walk is complete or truncated at the commit limit, and the graph's scope, limit and `user.email`. |
| `graphSearch` | `id`, `query` | `GraphMatches` | read | Rows whose message or author contains `query` (ignoring case), or whose id starts with it (4 or more hexadecimal digits). At most 10,000 matches (`MAX_MATCHES`). |
| `graphIndexOf` | `id`, `oid` | `GraphIndex` | read | The row of commit `oid`, if it is known yet, and why it has none (past the limit, outside the scope, or the graph is being replaced by the exact walk). |
| `graphRun` | `id`, `anchor`, `to: RunTo` | `GraphRun` | read | The commits of the run from `anchor` toward `to`, newest first; `capped` when it stopped at 200 commits (`MAX_RUN`). |
| `graphSearchHistory` | `id`, `query`, `skip: number`, `opId` | `GraphHistory` | read | Searches the whole history of the graph's scope, past the commits the graph loads, for `query`, from `skip` matches on. Runs as operation `opId`, which `opCancel` ends. |
| `graphLoadTo` | `id`, `oid`, `opId` | `GraphLoadTo` | app | Raises the tab's commit limit for this session just enough to load commit `oid`, replacing the graph one generation later; `TooOld` past the largest allowed limit, `NotInHistory` outside the scope. Runs as operation `opId`. |
| `graphIndexesOf` | `id`, `oids: string[]` | `GraphIndexes` | read | The rows of commits `oids` in the current graph, in the order asked, for a history search's marks. |
| `graphSetScope` | `id`, `scope: GraphScope` | `GraphLength` | app | Makes `scope` the scope of the tab's graph: a new graph one generation later, unless `scope` is the one last asked for and `user.email` (read again for Mine, and when the graph has none) is as the graph has it. |

`graphSetScope` answers with the new graph before any of its rows are known; its progress follows as
`GraphProgress`. Mine without an e-mail changes nothing. `graphIndexOf` answers "not found" for text
that is not a known id rather than refusing it
([layers.md](../architecture/layers.md#types-that-cross)).

## Working changes and the index

`src-tauri/src/commands/index.rs`, core `write/index_ops.rs`. Paths are repository-relative.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `stage` | `id`, `paths: string[]`, `opId?` | `null` | step | Stages `paths` as they are in the working tree, deletions and new files included (`git add --all`). A path ending in `/` stages the files inside it that are not ignored. |
| `unstage` | `id`, `paths: string[]`, `opId?` | `null` | step | Returns `paths` in the index to their state in HEAD (`git restore --staged`; `git reset` on a branch with no commits). |
| `stageLines` | `id`, `path`, `stamp`, `selection: LineSelection[]`, `opId?` | `null` | step | Stages the chosen lines of the file's unstaged diff. |
| `unstageLines` | `id`, `path`, `stamp`, `selection: LineSelection[]`, `opId?` | `null` | step | Unstages the chosen lines of the file's staged diff. |
| `discard` | `id`, `paths: string[]`, `opId?` | `null` | step | Throws away working-tree changes: tracked files return to their staged content; untracked files and folders named in `paths` are deleted. The interface confirms first. |

Reported scopes: `Index` for the four staging commands; `Worktree` and `Index` for `discard`. A
`stage`, `unstage` or `discard` with no paths returns at once and files no step.

Checks: `stage` and `unstage` check each path by its text with `Repo::check_relative` before any Git
command runs. Paths reach Git as literal paths on standard input, so a file named `*.txt` is that
one file ([writes.md](../architecture/writes.md#index_ops-and-patch)). Line staging reads the
file's diff again inside the turn and refuses when it is no longer the one the lines were chosen
from: `The file changed. Refresh and select again.` It also refuses a symbolic link or submodule
(`"PATH" is a symbolic link or submodule; stage the whole file instead.`), a file under a filter
such as Git LFS, and, for unstaging, a file staged for deletion. `discard` checks every path first
and discards nothing when one is outside the repository, reached through a symbolic link or a file,
neither tracked nor present, a tracked file that is now a folder, a tracked submodule that is now a
file or symbolic link, a separate repository, or a path it could not look at
([security.md](../architecture/security.md#what-a-removal-may-take)). It also discards nothing
when a path is a checked-out submodule: `GitPerseus does not change files inside a submodule. Open
the submodule as its own repository to discard changes there. Nothing was discarded.` A discard whose confirmation
promised undo is refused when what undo needs cannot be kept
([undo.md](../architecture/undo.md#confirmations-and-promises)).

## Commits and history

`src-tauri/src/commands/index.rs` (`commit`) and `history.rs`, core `write/commit_ops.rs`,
`write/history_ops.rs`, `write/reset_ops.rs` and `read/forecast.rs` (`reset_look`).

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `commit` | `id`, `message`, `amend: boolean`, `opId?` | `string` | step | Commits the index with `message` (`git commit -F -`), or rewrites the last commit with `amend`. Returns the new commit's id. |
| `cherryPick` | `id`, `oid`, `opId?` | `OpOutcome` | step | Applies commit `oid` on top of HEAD. |
| `cherryPickRun` | `id`, `oids: string[]`, `opId?` | `OpOutcome` | step | Applies the run `oids` (newest first) on top of HEAD, oldest first, as one step. |
| `revert` | `id`, `oid`, `opId?` | `OpOutcome` | step | Commits the inverse of commit `oid` (`git revert --no-edit`). |
| `reset` | `id`, `oid`, `mode: ResetMode`, `opId?` | `null` | step | Moves HEAD's branch to commit `oid`, soft, mixed or hard. A hard reset discards changes: the interface confirms first. A hard reset runs with `--no-recurse-submodules`: it never changes the work inside submodules, whatever `submodule.recurse` says. |
| `resetLook` | `id`, `oid` | `ResetLook` | read | What a reset of HEAD's branch to commit `oid` would change: the branch (null when HEAD is not on a branch with a commit), HEAD's commit (null when there is none), the commit's summary, the commits that would leave the branch (counted up to 10,000, with `leaves_more` past that), the files with uncommitted changes a stash saves (`changed`) and the submodules with changes inside (`in_submodules`), why the work cannot be saved now (`stopped`: an operation stopped or conflicted files; `intent_to_add`), and the ignored files in the way of the commit's files (`in_the_way`, the first 5 in `in_the_way_names`; `in_the_way_more` when more than 10,000 untracked paths under untracked folders were left to check against the ignore rules; and `in_the_way_kept`: whether undo can keep a copy of them, false when `in_the_way_more`). Ignored files inside a folder the status lists as untracked as a whole are counted. It reads the status as the changes panel does: in-process, or with `git status` where the repository's configuration needs Git (a filter driver, for example). |
| `resetTo` | `id`, `oid`, `plan: ResetPlan`, `branch`, `at`, `opId?` | `ResetDone` | step | Moves branch `branch`, which HEAD must be on at commit `at` (as the question showed them), to commit `oid` after saving the work it would lose, as `plan` says: `{ Keep: { name } }` creates branch `name` at `at` first, `"Stash"` stashes the uncommitted changes (untracked files too) as `Before resetting BRANCH to ID`, `"Discard"` does neither; `Keep` also stashes. The stash is made only when there are changes it saves (changes inside submodules are not). Then a hard reset with `--no-recurse-submodules`: for `Keep` and `Stash` made so that its copy of what it overwrites is kept for undo or it does not run; for `Discard`, exactly `reset`'s hard reset. Each part is its own step, all in one write turn. Returns what was done: `kept`, the new branch's name, and `stashed`, whether a stash was made. |
| `checkoutDetached` | `id`, `oid`, `opId?` | `null` | step | Detaches HEAD at commit `oid` (`git switch --detach`). |

Reported scopes: `Worktree`, `Index` and `Refs` for each write. `OpOutcome` is `Done` or `Conflicts`: a
conflict is an outcome, not an error.

Refusals: `commit` refuses an empty or whitespace-only message with `The commit message is empty;
write a message first.`, and says `Nothing is staged to commit; stage changes first.` when Git
committed nothing ([writes.md](../architecture/writes.md#commit_ops)). `oid` must be a full commit
id (`"OID" is not a full commit id.`) of a commit in the repository (`There is no commit ID in this
repository.`). A cherry-pick or revert of a merge commit is refused, ID being its first 10 digits:
`Commit ID is a merge commit. GitPerseus cannot ACTION a merge commit, because that needs a choice of
which parent to compare it with.` These are refused while an operation is stopped: `cherryPick`,
`cherryPickRun`, `revert`, `merge`, `flowMerge`, `rebase`, `rebaseInteractive`, `stashApply`,
`stashPop`, and `pull` (with `pullBranch` of the current branch). The refusal is `A OPERATION is in
progress. Continue or abort it first.` or `Some files have unresolved conflicts. Resolve them
first.` `cherryPickRun` needs at least two commits (`A cherry-pick of a run needs at least two
commits.`), holds at most 200 (`A selection holds at most 200 commits.`) and refuses an id given
twice (`Commit ID is given twice.`). A hard reset is refused when a tracked file was replaced on
disk by a folder: `"PATH" is tracked as a file but is now a folder; a hard reset would delete the
files inside it. Move them away first. Nothing was changed.`

`resetTo` checks everything before its first part, so a refusal changes nothing: `oid` and `at`
must be full commit ids (`That is not a full commit id.`), `oid` of a commit (`That commit is not
in this repository.`); HEAD must be on a branch (`HEAD is not on a branch. Switch to a branch to
reset it.`) with a commit (`There is no commit on the current branch yet.`), that branch must be
`branch` (`HEAD is no longer on that branch. Nothing was changed.`) at `at` (`The branch has moved
since the question was asked. Nothing was changed.`). For `Keep`, each `/`-separated part of the name must be
at most 250 bytes (`Each part of a branch name is at most 250 bytes long.`), a valid branch name (`That is not a valid
branch name.`) that no branch has (`A branch with that name already exists.`) and no tag or remote
branch has (`A tag or a remote branch already has that name.`). For `Keep` and `Stash`: no
operation may be stopped and no file conflicted, as above; no intent-to-add entry (`A file was
added with "git add -N", which Git cannot stash. Stage or remove it first. Nothing was changed.`);
the folder check above; and ignored files in the way of `oid`'s files must fit what undo keeps a
copy of (`Ignored files are in the way of files in the target and are too large to keep a copy of.
Move them away first. Nothing was changed.`, or, where undo keeps no copies, whenever any is in the
way, `Ignored files are in the way of files in the target, and undo cannot keep a copy of them in
this repository. Move them away first. Nothing was changed.`), all of them found (`Too many
untracked files are where the target has files to check each one. Move them away first. Nothing
was changed.` past 10,000 untracked paths to check; the interface's disabled reason leaves out
`Nothing was changed.`). `Discard` refuses nothing `reset` does not, but a HEAD not on
`branch` at `at`. No name or id is echoed. When a part fails or is cancelled, the parts after it
do not run and the message says what was done, read from the repository after the part stopped
(whether the new branch is at `at`, whether the stash list has a new entry, whether the branch is at
`oid`, whether files differ from HEAD), for example `The new branch was created; the reset did
not happen.`; when the branch did not move but files were rewritten (`Keep` and `Stash`), the
sentence ends `The reset may not have finished: some files were changed.` and the reset step is
filed so that undo puts the files back; a cancel that lands after the reset finished is a
success. A cancel of `Discard`'s reset stays `Cancelled`, as `reset`'s does. A cancel after a part is otherwise `GitFailed` with `Cancelled.` first in the detail,
and a cancel before any part stays `Cancelled`. A failure of the new branch is `The new branch
could not be created. Nothing was changed.`, with Git's words in the detail. `resetLook` refuses as
`resetTo` does for `oid`.

## Branches and tags

`src-tauri/src/commands/history.rs`, `remote.rs`, `flow.rs` and `priority.rs`, core
`write/branch_ops.rs` and `write/tag_ops.rs`.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `branchCreate` | `id`, `name`, `start`, `checkout: boolean`, `opId?` | `null` | step | Creates branch `name` at `start` (a branch, remote branch, tag or full commit id), switching to it when `checkout`. |
| `branchSwitch` | `id`, `name`, `opId?` | `null` | step | Switches to a local branch, or to the local branch for a remote one (made tracking it when there is none). |
| `remoteBranchSwitch` | `id`, `name`, `opId?` | `null` | step | Switches to the local branch for remote branch `name` (`origin/x`): local `x`, made tracking it when there is none. A local branch literally named `name` is not taken for it. |
| `branchRename` | `id`, `old`, `_new`, `opId?` | `null` | step | Renames local branch `old` to `new` (`git branch --move`). On the priority list, `new` takes `old`'s place. |
| `branchDelete` | `id`, `name`, `force: boolean`, `opId?` | `null` | step | Deletes local branch `name` (`git branch -d`, or `-D` with `force`). |
| `setUpstream` | `id`, `branch`, `remote`, `name`, `opId?` | `null` | step | Makes branch `name` on remote `remote` the upstream of local branch `branch`. |
| `unsetUpstream` | `id`, `branch`, `opId?` | `null` | step | Removes the upstream of local branch `branch` (`git branch --unset-upstream`). |
| `tagCreate` | `id`, `name`, `target`, `message`, `opId?` | `null` | step | Makes the annotated tag `name` on the commit `target` resolves to now, with `message`. Undo deletes the tag while it is still the tag object the step made. |
| `priorityBranches` | `id` | `string[]` | read | The repository's priority branches, most significant first. |
| `priorityBranchesSet` | `id`, `names: string[]` | `string[]` | app | Saves `names` (branch names and patterns) as the repository's priority list and returns the list as saved, repeats dropped. |
| `priorityPatternCheck` | `pattern` | `null` | read | Whether `pattern` can go on a priority list; refused with the reason otherwise. Reads nothing and runs no Git. |

Reported scopes: `Worktree`, `Index` and `Refs` for `branchSwitch`, `remoteBranchSwitch`, and
`branchCreate` with `checkout`; `Refs` for the others that write. `setUpstream` and `unsetUpstream`
can be cancelled when given an `opId`: a cancel stops the wait for the write turn and, for
`setUpstream`, `git remote` and the name check (`unsetUpstream` runs no Git before its write). A
cancel before the write writes nothing; once the write starts (`git branch --set-upstream-to`, the
two `git config` writes `setUpstream` uses when the remote branch is not fetched here, or `git
branch --unset-upstream`) it finishes, so a cancel never leaves one of the two settings without the
other. The priority list lives in the app's settings, keyed by the repository's common directory,
so worktrees of one repository share it. `priorityBranchesSet` and a
successful `branchRename` send `RepoChanged` with `Refs` to each open tab of the repository whose
list changed, so each graph is rebuilt with the list.

Checks: a branch name is refused unless `git check-ref-format --branch` accepts it unchanged and it
does not start with `-`: `"NAME" is not a valid branch name.` A new branch may not be `HEAD` or
start with `refs/`. Where a new local branch is made (`branchCreate`, `branchRename`'s new name,
`worktreeAdd`'s new branch, the flow start, `resetTo`'s `Keep`, and a remote switch that has to make
the local branch), each `/`-separated part of its name is at most 250 bytes (`Each part of a branch
name is at most 250 bytes long.`; Git accepts longer parts, then cannot make the reference's file).
Setting an upstream, pushing, and switching to a remote branch whose local branch exists are not
bounded. Missing branches are refused with `There is no branch named "NAME".` or `There
is no remote branch named "NAME".` A switch to a remote branch whose local name would be `HEAD`
(`remoteBranchSwitch`, or `branchSwitch` given a remote name) is refused with `"NAME" only names the
remote's default branch. Switch to that branch instead.` A switch to a branch checked out in another
worktree is refused with `NAME is checked out in the worktree at PATH.` `branchDelete` refuses the
branch checked out (`"NAME" is the branch checked out. Switch to another branch before deleting
it.`) and a branch checked out in another worktree; without `force`, Git's refusal of an unmerged
branch becomes `NotMerged`: `The branch "NAME" is not fully merged. Deleting it may lose commits.`
`setUpstream` refuses before anything is written unless `branch` is a local branch, `remote` is,
byte for byte, one of the names `git remote` lists in the same turn (`listed_remote`), and `name` is
a branch name. `unsetUpstream` refuses a branch with none: `NAME has no upstream to remove.`
`tagCreate` checks the name with `is_tag_name` before any Git command sees it, and refuses `Tag NAME
exists already.` and `A tag needs a message.` `priorityBranchesSet` refuses a name that is not a
more than 16 entries (`The priority list holds at most 16 branches.`, checked first), a name that
is not a branch name (`That is not a branch name.`), a pattern `priorityPatternCheck` refuses, and
a name not on the list before whose branch exists but would get no place because the list's
patterns already stand for 16 branches (`16 branches are priority branches already. Remove a
name or a pattern under Priority branches… first.`), and then changes nothing. The branches are
read for that last check only when the list holds a pattern and a name the saved list does not;
a move or a removal never reads them.
`priorityPatternCheck` refuses a pattern of more than 255 bytes (`A pattern is at most 255 bytes
long.`), one with more than 8 wildcards (`A pattern takes at most 8 wildcards (* or ?).`), and one
with no wildcard or that is not a branch name once every `*` and `?` is replaced by `x` (`A pattern
has the form of a branch name with * or ? in it, like release/*.`). These sentences never repeat
the pattern.

## Stashes

`src-tauri/src/commands/history.rs`, core `write/stash_ops.rs`.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `stashSave` | `id`, `message?`, `opId?` | `null` | step | Stashes all changes, untracked files included (`git stash push --include-untracked`). |
| `stashApply` | `id`, `index: number`, `oid`, `opId?` | `OpOutcome` | step | Applies stash entry `index` and keeps it. |
| `stashPop` | `id`, `index: number`, `oid`, `opId?` | `OpOutcome` | step | Applies stash entry `index` and drops it, unless the apply conflicts. |
| `stashDrop` | `id`, `index: number`, `oid`, `opId?` | `null` | step | Deletes stash entry `index` without applying it. The interface confirms first. |

Reported scopes: `Refs` for `stashDrop`; `Worktree`, `Index` and `Refs` for the others.

Checks: an entry is named by its index and its commit id as last listed. Inside the turn
`stash@{index}` must still be that commit, else `There is no stash entry N.` or `The stash list
changed. Refresh and try again.` `stashSave` says `There are no local changes to stash.` when Git
saved nothing ([writes.md](../architecture/writes.md#stash_ops)). `stashApply` and `stashPop` are
refused while an operation is stopped, as the history commands are (see
[Commits and history](#commits-and-history)).

## Merging, rebase and conflicts

`src-tauri/src/commands/history.rs`, core `write/history_ops.rs`, `write/rebase_interactive.rs`,
`write/conflict_ops.rs`, `write/merge_tool_ops.rs` and `resolve/ops.rs`.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `merge` | `id`, `rev`, `opId?` | `OpOutcome` | step | Merges `rev` (a branch, remote branch, tag or full commit id) into HEAD, fast-forwarding or not as the app's setting says. |
| `rebase` | `id`, `onto`, `opId?` | `OpOutcome` | step | Rebases the current branch onto `onto`. |
| `rebaseInteractive` | `id`, `plan: RebasePlan`, `opId?` | `OpOutcome` | step | Rebases the current branch's commits as the interactive rebase dialog's plan says. |
| `opContinue` | `id`, `dropSquashed: boolean`, `opId?` | `OpOutcome` | step, joins | Continues the merge, rebase, cherry-pick or revert in progress. |
| `opSkip` | `id`, `dropSquashed: boolean`, `opId?` | `OpOutcome` | step, joins | Skips the commit the rebase, cherry-pick or revert in progress stopped at. |
| `opAbort` | `id`, `opId?` | `null` | step, joins | Aborts the operation in progress with Git's own abort. |
| `conflictTake` | `id`, `path`, `side: ConflictSide`, `opId?` | `null` | step | Resolves the conflicted file by taking one side whole. |
| `conflictMarkResolved` | `id`, `path`, `opId?` | `null` | step | Resolves the conflicted file with its working-tree content (`git update-index --add --remove`). |
| `fileRead` | `id`, `path` | `string` | read | The working-tree file's text exactly as on disk, for the conflict editor. |
| `fileWrite` | `id`, `path`, `contents`, `expected?`, `opId?` | `null` | turn | Saves `contents` as the existing working-tree file, atomically. |
| `conflictSides` | `id`, `path` | `ConflictSides` | read | The conflicted file as each side has it, read from the index. |
| `mergeToolName` | `id` | `string` or `null` | read | The merge tool `merge.tool` names, read now; `null` when none is set or its name is not in the strict shape. |
| `conflictMergeTool` | `id`, `path`, `tool`, `opId?` | `MergeToolOutcome` | step | Opens the conflicted file in the merge tool the Git settings name and waits until it closes. `opCancel` ends the tool. |
| `conflictAutoResolve` | `id`, `paths: string[]?`, `opId?` | `AutoResolveRun` | turn | Merges each conflicted file again by function, class and key where every guard allows, writes it, and leaves it conflicted; `paths` (or, when `null`, every conflicted file). Answers each file's outcome ([auto-resolve.md](../architecture/auto-resolve.md)). |
| `conflictAutoResolved` | `id` | `AutoResolved[]` | read | The files resolved automatically and not accepted: recorded for this conflict, still conflicted, still holding what was written. |
| `conflictAutoAccept` | `id`, `paths: string[]`, `opId?` | `AutoAccept` | step | Marks each of `paths` resolved, each as its own step, only when it still holds what was written for this conflict; answers which were accepted, changed, no longer conflicted or failed. The record and the earlier content stay until the stop ends: undoing an accept lists the file again, with its conflict to put back. |
| `conflictAutoPutBack` | `id`, `path`, `evenIfChanged: boolean`, `opId?` | `PutBack` | turn | Gives the file back what it held before it was resolved automatically. `Changed`, with nothing written, when the file changed since and `evenIfChanged` is false. |

`step, joins`: a continue, skip or abort joins the open step of the operation it finishes when the
timeline has one; with none (the operation was not started here) it files a step of its own that
cannot be undone ([undo.md](../architecture/undo.md#what-a-step-is)). `fileWrite` is not a step: the
conflict editor has its own undo (`NOT_A_STEP` in `steps/spec.rs`). `conflictMergeTool` holds the
write turn while the tool is open, so the repository takes no other write meanwhile.
`conflictAutoResolve` and `conflictAutoPutBack` are not steps: the content from before is kept in
the git directory and put back by `conflictAutoPutBack`. Each path `conflictAutoAccept` accepts is
a `MarkResolved` step, which can be undone like `conflictMarkResolved`, also while the operation
is stopped. The accept keeps the file's record and saved content until the stop ends, so after
that undo the file is listed again and `conflictAutoPutBack` applies its usual checks; the same
holds for the undo of `conflictTake`.

Reported scopes: `Worktree`, `Index` and `Refs` for `merge`, `rebase`, `rebaseInteractive` and the
three operation commands; `Worktree` and `Index` for `conflictTake` and `conflictMergeTool`; `Index`
for `conflictMarkResolved` and `conflictAutoAccept`; `Worktree` for `fileWrite`,
`conflictAutoResolve` and `conflictAutoPutBack`. The four reads report nothing.

Refusals and checks:

- `merge` and `rebase` resolve `rev` and `onto` with `gix` and pass a reference name or commit id
  after `--end-of-options`. An unknown name is `There is no branch, tag or commit named "REV".`, a
  full commit id not in the repository `There is no commit ID in this repository.`, and a name
  that leads to no commit `"REV" does not point at a commit.` The same applies to `branchCreate`'s
  `start`, `tagCreate`'s `target` and `worktreeAdd`'s `start`. Both refuse while an operation is
  stopped, as the history commands do.
- `rebaseInteractive` refuses `The branch changed since you opened this. Open it again.`, `Commit or
  stash your changes first.`, `Nothing would be left.` and `A reworded or squashed commit needs a
  message.`, among them; it also refuses what `rebaseList` refuses, a message that is not stored
  as UTF-8 for a reworded or joined commit, and a plan that does not fit its rules
  ([writes.md](../architecture/writes.md#rebase_interactive)).
- `opContinue`, `opSkip` and `opAbort` refuse when nothing is in progress: `No merge, rebase,
  cherry-pick or revert is in progress, so there is nothing to ACTION.` `opContinue` refuses while
  files are conflicted (`N file still has conflicts. Resolve each one before continuing the
  OPERATION.`, plural `files still have`), changes Git was not given (`Stage your changes or
  discard them, then continue.`) and, after a refused message, staged changes (`Continue tries
  again only the message you typed, not the changes you staged. Stash them first, then
  continue.`). With nothing in progress but conflicted files left, the "nothing to ACTION"
  sentence adds `The conflicted files (from applying a stash, say) are finished by resolving each
  one.` `opSkip` refuses a merge: `A merge has no commit to
  skip. Continue it or abort it.` At a stop of a rebase the app started where squashed commits
  would be dropped, both answer with the error kind `ConfirmDrop` until called with
  `dropSquashed: true`.
- `conflictTake` and `conflictMarkResolved` refuse a path the index does not list as conflicted
  (`"PATH" has no conflict to resolve.`) and a path inside a folder that is a symbolic link or a
  file. `conflictTake` also refuses a submodule on either side and a folder in the working tree at
  the path ([writes.md](../architecture/writes.md#conflict_ops)).
- `fileRead` refuses a symbolic link, a folder, anything not a regular file, a missing file, a file
  over 8 MiB, binary content and text that is not valid UTF-8
  ([reads.md](../architecture/reads.md#files)).
- `fileWrite` refuses a path outside the working tree or inside a git directory, a path through a
  symbolic link, anything not an existing regular file, and text over 8 MiB (`"PATH" was not saved:
  the text is larger than the 8 MiB limit.`), and a read-only file (`"PATH" was not saved: it is
  read-only. Make it writable, then save again.`). With `expected`, it writes nothing and fails as
  `FileChanged` when the file on disk is no longer exactly that text.
- `conflictSides` acts on `path` only when it is, byte for byte, a path the index lists as
  conflicted when read now.
- `conflictMergeTool` acts on `path` only when it is, byte for byte, a path the index lists as
  conflicted now. It refuses a path that starts with `-`, holds a line break, a double quote, a
  backslash or a control character, a side that deleted the file, a symbolic link or submodule on
  a side, a tool that runs in a terminal, a tool whose program is certainly not there, and no tool
  set: `No merge tool is set in your Git
  settings (merge.tool), or its name is not one GitPerseus accepts.` The tool's name comes from the
  settings, read by the core; `tool` is only compared with it: `Your Git settings now name TOOL as
  the merge tool. Open the file in TOOL to use it.`
  ([writes.md](../architecture/writes.md#merge_tool_ops)).
- `conflictAutoResolve` refuses when no merge, rebase, cherry-pick or revert is in progress:
  `Conflicts are resolved automatically only while a merge, rebase, cherry-pick or revert is
  stopped.` It tries a path of `paths` only when it is, byte for byte, a conflicted path the index
  lists now. A file it does not write is answered as `Left` (with a reason), `NotTried` or `Failed`;
  a failure for one file does not stop the others. A cancel during a run ends it: the file it is
  on and every later one are answered as `NotTried` (`Cancelled`) and not written, the files
  resolved before stay written, and the command still answers normally. A cancel while it waits
  for the write turn fails it as `Cancelled`.
- `conflictAutoAccept` answers, without stopping the others: a path that is not conflicted in
  `notConflicted`; one that changed since, or was not resolved automatically for this conflict,
  in `changed`; and in `failed` a path `Repo::check_relative` refuses, and any other error for one
  path. A conflicted path inside a folder that is a symbolic link (or a file) is answered in
  `changed`: the file cannot be read there to check it.
- `conflictAutoPutBack` refuses a path `Repo::check_relative` refuses. It refuses a path with no
  record for this conflict, or no longer conflicted, with `"PATH" was not resolved automatically,
  so there is no conflict to put back.`, and a missing copy of the earlier content with `"PATH"
  cannot be put back: its content from before it was resolved automatically was not found.`

## Remotes and sync

`src-tauri/src/commands/remote.rs`, `flow.rs` (`pushTag`) and `auto_fetch.rs`, core
`write/remote_ops.rs`, `write/remote_manage.rs`, `write/github_remote.rs` and `write/clone_url.rs`.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `clone` | `url`, `dest`, `opId` | `RepoInfo` | no turn | Clones `url` into a new folder inside `dest`, named from the address as Git names it, and opens it in a tab. On failure or cancellation nothing this call created is left behind. |
| `pickDirectory` | | `string` or `null` | app | Shows the picker titled `Choose Where to Clone`. The folder returned is the one `clone` accepts until the next pick. |
| `fetchAll` | `id`, `opId` | `null` | step, no undo | Fetches every remote: one `git fetch --prune -- NAME` each, in the order `git remote` lists them. One failing does not stop the others; the error names those that failed. |
| `fetchRemote` | `id`, `remote`, `opId` | `null` | step, no undo | `git fetch --prune -- REMOTE` for one remote. |
| `fetchAddedRemote` | `id`, `remote`, `opId` | `AddedFetch` | step, no undo; step | Fetches a remote just added; when the fetch ended well and it is still the only remote, its branches are matched by name (`matchUpstreams`, an undoable step). Returns the number matched and, when the match failed after a fetch that ended well, its error (`Fetched NAME, but could not match its branches by name.`). |
| `pull` | `id`, `mode: PullMode?`, `opId` | `OpOutcome` | step | Pulls the current branch from its upstream: a fetch, then a merge or rebase as `mode` says (`null`: the saved `pull_mode` setting). |
| `pullBranch` | `id`, `branch`, `mode: PullMode?`, `opId` | `OpOutcome` | step | Pulls local branch `branch`: the current branch as `pull` does; any other by a fast-forward only, with no checkout. |
| `pushBranch` | `id`, `branch?`, `to: PushTo?`, `forced: ForcedPush?`, `opId` | `CoreError` or `null` | step, no undo | Pushes `branch` (`null`: the current branch) to its upstream, or to `to`. `forced` pushes with `--force-with-lease`. Returns a notice when a forced push went through but writing the upstream after it did not (a push that is not forced sets the upstream through Git's `--set-upstream`). |
| `pushTarget` | `id`, `branch?`, `to: PushTo?` | `PushTarget` | read | Where a push would go and where its remote branch was at the last fetch: what a force push confirmation shows and leases on. |
| `pushTag` | `id`, `name`, `opId` | `null` | step, no undo | Pushes tag `name` to the active remote, not forced. |
| `deleteRemoteBranch` | `id`, `remote`, `name`, `seenOid`, `opId` | `null` | step, no undo | Deletes branch `name` on `remote` with a lease on `seenOid`, the commit the interface showed for `REMOTE/NAME`. |
| `remoteAdd` | `id`, `name`, `url`, `opId?` | `null` | step | Adds remote `name` with a GitHub address. Nothing is fetched. |
| `remoteSetActive` | `id`, `name`, `opId?` | `null` | step | Makes remote `name` the active remote (`perseus.activeRemote`), the one a first push and pull requests default to. |
| `remoteRename` | `id`, `old`, `_new`, `opId?` | `null` | step | Renames a remote (`git remote rename`); its branches, the upstreams naming it and the active remote follow. |
| `remoteSetAddress` | `id`, `name`, `url`, `opId?` | `null` | step | Points a remote at a GitHub address (`git remote set-url`). A separate push address is left as it is. |
| `remoteLook` | `id`, `name` | `RemoteLook` | read | What removing the remote takes away, looked at now, in-process. |
| `remoteRemove` | `id`, `name`, `confirmed: RemoteLook`, `opId?` | `null` | step | Removes a remote (`git remote remove`); refused when the remote changed since `confirmed` was looked at. |
| `githubRemoteCheck` | `url` | `GithubRepo` | read | Whether `url` can be added as a remote, by the rule `remoteAdd` applies: the owner and repository it names, or the refusal. Reads and runs nothing. |
| `opCancel` | `opId` | `void` | app | Cancels running operation `opId`. Does nothing when no such operation is running. |
| `promptAnswer` | `promptId: PromptId`, `answer?` | `void` | app | Answers the credential prompt shown; `null` cancels it, which fails its Git command as `PromptRefused`. Ignored when that prompt is no longer pending. |
| `promptCurrent` | | `PromptRequest[]` | read | The credential prompts waiting for an answer now, oldest first. Holds no answer. |
| `windowVisible` | `visible: boolean` | `void` | app | The window was shown or hidden: background fetches pause while it is hidden. |
| `fetchStatus` | `id` | `FetchStatus` | read | Whether the repository's background fetches are failing, and when it was last fetched. |

How these run ([writes.md](../architecture/writes.md#remote_ops)):

- Fetch, pull, push, `pushTag` and `deleteRemoteBranch` register `opId` and send `OpProgress` with
  it. Their runs talk to a server through `net_plan`, which may let the GitHub sign-in answer an
  HTTPS run to GitHub ([github.md](../architecture/github.md#when-the-token-answers-git)).
- `clone` is a free function with no repository and no write turn (`FREE_FUNCTIONS` in
  `steps/spec.rs`). It sends `OpProgress`, and `ClonePasswordIgnored` before Git runs when the
  address held a password.
- `pushTarget` reads in-process and takes no write turn (`RepoWriter::push_target`).
- A push, a deleted remote branch and a pushed tag cannot be undone. A push that went through (a
  branch or a tag) ends undo for the steps before it. A fetch is filed as a step with nothing to
  undo.
- A pull is undone by taking the branch back; what was fetched stays.

Reported scopes: `Refs` for the fetches, the pushes, `deleteRemoteBranch`, the upstream and remote
writes; `Worktree`, `Index` and `Refs` for `pull`, `pullBranch` and `remoteBranchSwitch`. A fetch or
pull that succeeded sends `FetchStatusChanged`; so does a push that reached the remote while
background fetches were failing (`auto_fetch::by_hand`).

Refusals and checks:

- `clone`: `dest` must be the folder `pickDirectory` returned last in this run, else
  `PathOutsideRepo` with `Choose the folder to clone into with the folder picker, then clone again.`
  The address passes the clone gate (`write/clone_url.rs`), whose refusals begin `This address
  cannot be cloned: `. A password in the address is cut out before Git runs and asked for through
  the credential prompt
  ([security.md](../architecture/security.md#a-password-in-a-clone-address-never-reaches-git)).
- A remote name from the interface must be, byte for byte, one `git remote` lists, or it is refused
  before Git runs: `There is no remote named "NAME".` (`There is no remote with that name.` for a
  name that may hold a secret). This holds for `fetchRemote`, `fetchAddedRemote`, `setUpstream`,
  `deleteRemoteBranch`, `remoteSetActive` and a push's `to.remote` (`pushTarget` compares
  `to.remote` with the configuration's list, read in-process). A listed name is also refused when it
  starts with `-` (`The remote "NAME" cannot be used: its name starts with "-".`) or is `.` (`The
  remote "." cannot be used: Git reads "." as this repository.`).
- `remoteRename`, `remoteSetAddress` and `remoteRemove` refuse, inside their turn, a name that is
  not one `git remote` lists, a name that starts with `-`, and a remote set up outside the
  repository's own configuration file (`The remote "NAME" is set up outside this repository's own
  settings; GitPerseus changes only this repository's.`)
  ([writes.md](../architecture/writes.md#remote_manage)). `remoteLook` checks nothing and runs no
  Git: it reads in-process, and a name that is not a remote gets an empty look.
- Several remote-name refusals have a second form without the name, used for a name that may hold a
  secret (`There is no remote with that name.`, `That remote cannot be used: …`).
- `pull` refuses a detached HEAD, a branch with no valid upstream (`NAME has no upstream. Set one
  from its menu.`) and an operation in progress. `pullBranch` finds `refs/heads/BRANCH` before any
  Git command sees the name and refuses a branch checked out in another worktree, and a branch that
  cannot be fast-forwarded: `NAME is already ahead of FROM: there is nothing to pull.` or `NAME
  cannot be pulled without switching to it: …`.
- `pushBranch` finds a named branch as `refs/heads/BRANCH` before any Git command sees it. With no
  `to`, a branch with no upstream on a remote is refused: `NAME has no upstream. Choose where to
  push it.` A forced push is planned afresh in the turn and refused when it would go elsewhere or
  send another commit: `The push changed since you confirmed it. Push again to see what it does
  now.` A push that is not forced and that the remote refuses because its branch has commits this
  one lacks fails as `PushRejected`, read from Git's `--porcelain` status line.
- `deleteRemoteBranch` refuses `HEAD` (`REMOTE/HEAD only points at the remote's default branch, so
  it is not deleted.`, without `REMOTE/` for a remote name that may hold a secret), a name that is
  not a branch name or not present here, and a `seenOid` that is not where this repository's copy is
  now (`REMOTE/NAME has moved since you looked at it …`).
- `remoteAdd` and `remoteSetAddress` accept an address only when `GithubRemote::parse` accepts it:
  `https://github.com/OWNER/REPO`, `git@github.com:OWNER/REPO` or `ssh://git@github.com/OWNER/REPO`,
  with an optional `.git` and trailing `/`. Each refusal begins `This address cannot be added: ` and
  does not repeat the address
  ([security.md](../architecture/security.md#which-addresses-are-accepted)). `remoteAdd` refuses a
  name outside the rule (`"NAME" is not a valid remote name: use letters, digits, ".", "_" and
  "-".`, or `That is not a valid remote name: …` for a name that may hold a secret). It refuses the
  name of an existing remote with `A remote named "NAME" already exists.`, and a name that differs
  from one only in letter case with `A remote named "NAME" already exists; names that differ only in
  letter case would share its branches.`, NAME being the existing remote. `remoteRename` refuses
  `The name is unchanged.`, a new name that differs only in letter case, a fetch setting written by
  hand, and branches already under `refs/remotes/NEW/`. `remoteSetAddress` refuses `The address is
  unchanged.` and a remote with more than one address.
- `remoteRemove` takes the look again in the turn and refuses when it differs: `The remote changed
  since you confirmed. Open the dialog again.` It also refuses when a branch tracking the remote has
  more than one upstream setting.
- `clone` also refuses a `dest` that does not exist (`The folder PATH does not exist.`).
- `pushTag` refuses a tag that does not exist (`There is no tag named “NAME”.`) and a repository
  with no remote to push to (`There is no remote to push to. Add a remote first.`); a tag the remote
  refuses fails as `The remote refused tag NAME: ` followed by Git's words from its status line.

## GitHub

`src-tauri/src/commands/github.rs` and `github_repos.rs`, core `github/`. The sign-in, the token,
the two hosts and how answers are treated are on [github.md](../architecture/github.md). The token
and the device code do not reach the interface: it gets the user code, the login name and the key's
fingerprint.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `githubStatus` | | `GithubStatus` | read | What the GitHub section shows. The first call reads the Keychain. |
| `githubConnectStart` | | `number` | app; GitHub | Starts connecting by the device flow in a thread of its own and returns the connect's id. A connect still running is cancelled first. |
| `githubConnectStatus` | | `ConnectStatus` | read | The running connect (asking for a code, or waiting with the code to enter), or how the last one ended. Reads memory only. |
| `githubConnectCancel` | `connect: number` | `void` | app | Stops connect `connect` if it is still the current one; nothing it got is kept. |
| `githubOpenDevicePage` | | `null` | app | Opens `https://github.com/login/device` in the default browser. |
| `githubConnectShow` | `connect: number` | `ConnectShown` or `null` | app | The first call for a connect with its code puts the user code on the clipboard and opens the device page, and says whether each worked; a later call does neither and answers the same. |
| `githubGenerateKey` | | `GithubStatus` | app; GitHub | Makes the app's SSH key and adds it to the account; on failure no key is left. |
| `githubRemoveKey` | | `GithubStatus` | app | Deletes the app's SSH key from this Mac; it stays listed on GitHub. |
| `githubDisconnect` | | `GithubStatus` | app | Forgets the sign-in (the Keychain item and memory); the key, if any, stays. |
| `githubReposStart` | `refresh: boolean` | `number` | app; GitHub | Starts listing the person's repositories for the picker in a thread of its own and returns the listing's id. Unless `refresh`, the list loading or loaded this session is the answer, with no request. |
| `githubReposRead` | `from: number` | `RepoPage` | read | The session's list from position `from` on, and how the listing stands. Reads memory only. |
| `githubReposCancel` | `listing: number` | `void` | app | The picker closed: the listing stops if still loading and its part-list is dropped. |
| `githubOwners` | `id: number?` | `string[]` | read | The owners a repository can be created for: the account's login, then the organisations seen in repository listing `id`, a listing id from `githubReposStart` (`null`: the current listing). Empty when no account is signed in. No request. |
| `githubPickFolder` | | `string` or `null` | app | Shows the picker titled `Create Repository on GitHub in Folder`. The folder returned is the one `githubCreate` accepts until the next pick. |
| `githubCreate` | `input: NewRepo`, `opId` | `GithubCreated` | GitHub; step | Creates a repository on GitHub, either from a new folder (`git init` there first, then `origin` added) or by publishing the open repository (a remote added, the current branch's upstream set, then pushed). |
| `githubFork` | `id`, `remote`, `name`, `opId` | `GithubForked` | GitHub; step | Forks the remote's GitHub repository into the account, waits for it (up to 30 s) and adds it as remote `name`. The active remote does not change. |
| `githubRelated` | `id` | `Related` | GitHub | The repository this one's GitHub repository was forked from and its first 100 forks. Empty, with no request, when there is no GitHub remote or no account that can list. |
| `githubOpen` | `id`, `what: Open` | `null` | app | Opens a remote's repository, a branch or a commit on GitHub in the browser, the address built by the core from checked parts. |
| `githubAccessOpen` | `id`, `remote` | `boolean` | app | Opens the page of the access finding held for remote `remote` (`crate::access`): GitPerseus's access page in the person's GitHub settings, the organisation's sign-on page, or the repository's page, and answers `true`. `remote` is only compared with the names the marks are held by; with none held for it, opens nothing and answers `false`. The address is built by `GithubPage` from the app's own mark. |
| `githubAppAccessOpen` | | `null` | app | Opens GitPerseus's access page in the person's GitHub settings (`https://github.com/settings/connections/applications/<client id>`), for the repository list's **Grant access on GitHub**. |

`githubConnectStart` and `githubReposStart` are synchronous on purpose, so starts and cancels run in
the order the interface sent them; neither reads the Keychain or makes a request itself. Both refuse
when sign-in is not set up in the build: `GitHub sign-in is not set up in this build.`

`githubCreate` and `githubFork` make their request outside every write turn; the local writes after
it are the ordinary steps (`remoteAdd`, and for a publish `setUpstream` and the push). Each logs its
request as an action naming only the owner and repository (`Create OWNER/NAME on GitHub`, `Fork
OWNER/NAME on GitHub`). Once something was made, a failure of `githubCreate` comes back in its
`notice`, the sentence saying what exists. The one exception is a publish's push the sign-in could
not answer, returned as an error of kind `SignInFailed` whose message says what exists.

Cancelling: `githubCreate` stops before or during `git init`, before the request, or during the
push; a request already sent is
not taken back. `githubFork` stops before the request or while it waits for the fork (`Stopped
waiting. The fork is still being made on GitHub: add it from "Add a remote" in a minute.`).

Reported changes: `githubCreate` sends `RepoChanged` with `Refs` for the new tab when a folder was
given, and a publish's push reports as a push does. A publish that stops before its push sends no
`RepoChanged` itself (see [Shared rules](#shared-rules)). `githubFork` sends `RepoChanged` with
`Refs` only when it ended well, since a failure or a cancel adds no remote.

Refusals and checks:

- `githubCreate` and `githubFork` refuse, before anything is made, no sign-in (`Sign in to GitHub
  again.`) and a sign-in without the `repo` permission.
- `githubCreate` checks the name (1 to 100 letters, digits, `.`, `-` and `_`; not `.`, `..`,
  `.git`, or starting with `-`) and the description (`A description is at most 350 characters, on
  one line.`; no control or format character), and refuses
  an owner `githubOwners` did not give: `Choose an owner from the list.` A folder must be the one
  `githubPickFolder` returned last, else `PathOutsideRepo` with `Choose the folder with the folder
  picker, then create the repository again.`; it must exist and must not be a Git repository
  already (`PATH is a Git repository already. Open it, then publish it to GitHub.`). Exactly one of
  `folder` and `publish` must be given: `Give a folder or an open repository to create the
  repository from.`
- `githubFork` takes the source only from remote `remote`'s address, when `remote` is, byte for
  byte, a configured remote and its address passes the address check: else `That remote is not a
  GitHub repository.` The new remote's name must pass the remote-name rule and not be taken. A
  fork GitHub has not finished within 30 s fails with `The fork is still being made. Add it from
  "Add a remote" in a minute.`
- `githubOpen` builds the page address in the core. A repository or branch page needs a remote that
  is a configured GitHub remote, else `That remote is not a GitHub repository.` A commit opens in
  the active remote's repository, else `The active remote is not a GitHub repository.` A branch
  name that is not valid, or a commit id that is not 40 or 64 hexadecimal digits, is refused with
  `This cannot be opened on GitHub.`
- `githubGenerateKey` refuses with no sign-in (`Connect to GitHub first.`), while a key is being
  made (`An SSH key is already being made.`), and in measurement mode (`This run of GitPerseus keeps no
  files.`).

## Pull requests

`src-tauri/src/commands/pulls.rs` and `pull_panel.rs`, core `github/pulls.rs`, `pull_list.rs`,
`pull_merge.rs` and `write/pull_ops.rs`. What the interface sends (a `PrInput`, a number) is
compared with what the core has just read or holds, or checked by shape, and is not passed to Git.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `prEntry` | `id` | `PrEntry` | read | What the entry to create a pull request offers now: the dialog with its preset, disabled with a reason, sign in, or connect again. No request. |
| `prPeople` | `id` | `PickList<string>` | GitHub | The people who can be assigned in the repository's GitHub repository, for Reviewers and Assignees. At most 1,000; `capped` when there were more. |
| `prLabels` | `id` | `PickList<Label>` | GitHub | The labels of the repository's GitHub repository. At most 1,000. |
| `prCreate` | `id`, `input: PrInput`, `opId` | `PrOutcome` | GitHub; step, no undo | Creates the pull request from the current branch, pushing it first when `input.push`. |
| `prRefresh` | `id` | `PrRefresh` | GitHub | The open pull requests from the current branch, held for opening, the branch and active remote they are for, and how the account stands. |
| `prOpen` | `id`, `number: number` | `null` | app | Opens pull request `number` in the browser: only a number the core holds for the repository as it is now. |
| `prList` | `id`, `filter: PrFilter` | `PrList` | GitHub | The open pull requests of the repository's GitHub repository, the first 100, newest first, filtered in the core. One request. |
| `prCheckout` | `id`, `number: number`, `opId` | `null` | step | Checks out a pull request the held list has: a head in this repository as its remote branch (fetched first when missing); a fork's head fetched as `pr/N`, then switched to. |
| `prMerge` | `id`, `number: number`, `method: MergeMethod`, `headOid`, `opId` | `null` | GitHub; step, no undo | Merges the pull request on GitHub while its head is still `headOid`. Nothing local changes. |
| `prOpenList` | `id` | `null` | app | Opens the repository's pull request page on GitHub in the browser. |

`prCreate` takes the write turn for a fresh look at the branch and the remote, then pushes through
the ordinary push (a push step that cannot be undone), then makes its requests outside the turn. It
sends `PrCreateSending` once the push has ended (or there is none) and the first request is about to
be made. It is logged as one action, `Create pull request BRANCH into TARGET`; the title,
description, labels and logins reach no log entry. `opCancel` stops it while it pushes, and before
the first request.

`prCheckout` files a fetch step when it fetches: a fork's head fetched into `pr/N` cannot be undone
(`delete that branch if you no longer want it`), the remote's fetch has nothing to undo. The switch
that follows is an undoable step. `opCancel` stops the fetch. Its fetch does not update the fetch
status or restart the auto fetch interval.

`prMerge` sends its request outside the turn. Its step, `PullRequestMerge`, is recorded afterwards
through a queue per repository. A merge GitHub made cannot be undone (`Cannot be undone: it was
done on GitHub.`); a request GitHub refused is filed as a step with nothing to undo; a refusal
before the request files no step.
When a merge GitHub made could not be recorded, `MergeNotRecorded` is sent. `opCancel` stops it only
before the request (`Cancelled. Nothing was merged.`).

Neither `prCheckout` nor `prMerge` calls `events::repo_changed` itself (see
[Shared rules](#shared-rules)).

Refusals and checks:

- `prPeople`, `prLabels`, `prCreate` and `prMerge` refuse an account that is not signed in or lacks
  the `repo` permission before any request.
- `prCreate` refuses an empty title (`The title is empty.`), a title over 256 characters, a
  description over 65,536 characters, more than 15 reviewers, 10 assignees or 20 labels, and a login
  or label that cannot be sent to GitHub. Its fresh look must find the same branch, remote, remote
  branch and owner and repository the dialog opened with, and a listed target; else `The branch or
  the remote changed. Open the dialog again.` The look is taken again after the push. With
  `input.intoParent`, the target must be the parent's default branch as held, else the same
  sentence; with no parent held: `The repository this one was forked from is not known. Refresh the
  pull requests, then try again.`
- `prCheckout` and `prMerge` act on `number` only when the held list has it for the repository,
  remote and account as they are now: `This pull request is not in the list GitPerseus holds. Refresh
  and look again.` The head, its commit and the base used are the held ones.
- `prMerge` refuses a stale list or a `headOid` that differs from the held head, a draft (`This is
  a draft.`) and a method the repository does not allow.
- `prOpen` refuses a number the core does not hold: `This pull request is not one GitPerseus knows for
  this branch.` `prOpenList` refuses a repository whose pull requests are not on GitHub.

## Worktrees

`src-tauri/src/commands/worktree.rs`, core `write/worktree_ops.rs`.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `worktreeLook` | `id`, `path` | `WorktreeLook` | read | What removing the linked worktree at `path` would lose, looked at now: its uncommitted files and the commits only its branch has (counted up to 10,000). |
| `worktreeAdd` | `id`, `folder`, `branch`, `start?`, `opId?` | `string` | step | Adds a linked worktree at `folder` with `branch` checked out (made at `start` when given). Returns its path, to open in a tab. |
| `worktreeRemove` | `id`, `path`, `deleteBranch: boolean`, `confirmed: WorktreeLook`, `opId?` | `null` | step | Removes the linked worktree at `path`, and its branch when `deleteBranch`, as one step. |
| `worktreeOpen` | `id`, `path` | `RepoInfo` | app | Opens the worktree at `path` in a tab, or activates the tab it is already open in. |
| `worktreePickFolder` | | `string` or `null` | app | Shows the picker titled `Choose the New Worktree's Folder`. |

Reported scopes: `Refs` for `worktreeAdd` and `worktreeRemove`. Undo removes an added worktree (not
forced) or adds a removed one again; uncommitted files do not come back.

Checks: `worktreeLook` and `worktreeRemove` act on `path` only when it is, byte for byte, the path
of a linked worktree listed now, not the main one's: else `That worktree is no longer listed.`
`worktreeOpen` acts on a path only when the worktree list gives it, byte for byte, and refuses
otherwise with the same sentence. A new worktree's folder must be a full path (`"FOLDER" is not a
full path.`), outside the repository (`Choose a folder outside the repository.`), and missing or
empty (`FOLDER exists and is not empty.`); `worktreeAdd` refuses `A branch named BRANCH exists.` for
a new branch, and for an existing one `There is no branch named "BRANCH".` or `BRANCH is checked out
in the worktree at PATH.` `worktreeRemove` refuses the worktree this tab shows (`This tab shows this
worktree. Remove it from another tab.`), a locked one (`NAME is locked. Unlock it with git worktree
unlock, then remove it.`), and one that differs from `confirmed`: `The worktree changed since you
confirmed. Open the dialog again.` It deletes only the branch `confirmed` named
([writes.md](../architecture/writes.md#worktree_ops)). `worktreePickFolder`, `pickDirectory` and
`githubPickFolder` refuse a picked folder whose path is not valid UTF-8 with `The chosen folder's
path cannot be used: it is not valid UTF-8.`

## Git flow

`src-tauri/src/commands/flow.rs`, core `write/flow_ops.rs` and `read/flow.rs`. The settings are Git
flow's own `gitflow.*` keys in the repository's configuration ([git-config.md](git-config.md)).

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `flowSetup` | `id`, `settings: FlowSettings`, `opId?` | `null` | step, no undo | Writes the git flow settings, one `git config` per key, as one step. Then adds the production and development branches at the end of the priority list, each when it is not on it and was not named by settings ready before, while the list holds fewer than 16. |
| `flowSetupCheck` | `id`, `settings: FlowSettings` | `null` | read | What `flowSetup` would refuse, except that the development branch exists yet, before the interface creates it. |
| `flowFinishPlan` | `id`, `branch` | `FinishPlan` | read | The plan for finishing a feature, release or hotfix branch: what is left, what is done, why nothing can run now and what to say. |
| `flowMerge` | `id`, `rev`, `into`, `opId?` | `OpOutcome` | step | Merges `rev` into `into` as a finish does: a merge commit whatever the fast-forward setting says. |
| `flowBranchDelete` | `id`, `branch`, `opId?` | `null` | step | Deletes the flow branch at the end of a finish: a forced delete, `Delete branch NAME`, that undo brings back. |

`flowSetup` cannot be undone: once a `git config` ran, its settings are changed again in the Git
flow settings dialog (`Cannot be undone here: change it in Git flow settings.`). Reported scopes:
`Refs` for `flowSetup` (and each other tab of the repository when the priority list changed),
`flowBranchDelete`; `Worktree`, `Index` and `Refs` for `flowMerge`. On success `flowSetup` reports
after it has updated the priority list.

Refusals, before any Git command runs: `Make a first commit before setting up git flow.`, `The
production and development branches must be two different branches.`, `There is no branch named
“NAME”.`, an empty or invalid prefix (`“PREFIX” cannot be the prefix of KIND branches.`),
overlapping prefixes, a branch that begins with a prefix, and a version tag prefix that
cannot begin a tag name. `flowMerge` refuses, inside its turn, unless HEAD is the local branch
`into`: `INTO is not the current branch any more. Finish again: it carries on from where things
are.` `flowBranchDelete` refuses, inside its turn, a branch that is no flow branch and one a target
does not contain: `NAME is not merged into TARGET yet.`; then the checks of `branchDelete`
([writes.md](../architecture/writes.md#flow_ops)).

## Undo steps

`src-tauri/src/commands/steps.rs`, core `steps/engine.rs` and `write/undo_ops.rs`. The timeline,
the checks and what each kind's undo does are on [undo.md](../architecture/undo.md).

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `stepsList` | `id` | `StepList` | read | The repository's steps, newest first, and what Cmd+Z means there. |
| `undoPlan` | `id` | `UndoPlan` | read | What undoing the step Cmd+Z means would do, with every check run; or why it cannot be done. |
| `undoRun` | `id`, `step: number`, `opId?` | `UndoDone` | step, no undo | Undoes step `step`, or finishes its undo, when it is still what Cmd+Z means. The checks run again first; a refusal changes nothing. |
| `undoDrop` | `id`, `step: number`, `givesUp: string[]`, `givesUpStaging: boolean`, `opId?` | `null` | turn | Drops a partly undone step whose finish cannot be checked; it can then no longer be undone. The working files, index and references do not change; the step's saved copies (`<git dir>/perseus/undo/`) are deleted, and the content and staging area it had not put back are given up. |
| `undoCover` | `id`, `request: CoverRequest` | `Cover` | app | Whether the write a confirmation asks about (a discard, a hard reset, a change of references) will be undoable. A yes is kept as a promise for that write. |

An undo is itself a step, of kind `Undo`, which cannot be undone (`An undo cannot be undone.`).
`undoRun` reports `Worktree`, `Index` and `Refs` whatever the outcome; the undo of a rename gives
the branch its place on the priority list back under its old name. `undoDrop` runs no Git command:
with an `opId` a cancel stops it only while it waits for the write turn; once it has the turn it
ends as it would have. It reports no `RepoChanged`; the timeline change arrives as `StepsChanged`. `stepsList` and `undoPlan`
may first close the steps of an operation that ended outside the app, which sends `StepsChanged`.
`undoPlan` also sends it when it finds that Git removed a step's saved data.

Refusals: `undoRun` refuses a target that changed: `The newest step changed. Press ⌘Z again.`
`undoDrop` refuses a step whose undo is not stuck (`Nothing was dropped: this step's undo is not
stuck.`) and a drop that would give up more than `givesUp` and `givesUpStaging` named: `This step
changed while you were asked. Look again.` The paths in `givesUp` are only compared, not acted on or
shown ([undo.md](../architecture/undo.md#dropping-a-stuck-step)).

## Terminal

`src-tauri/src/commands/terminal.rs`, core `terminal.rs`. A terminal is a pseudo-terminal running
the person's login shell; nothing here goes through a write turn.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `termOpen` | `id`, `cols: number`, `rows: number`, `onData: Channel<ArrayBuffer>` | `number` | app | Starts a terminal in the repository's root with the login shell and environment, and returns the session's id. A session the tab already has is replaced and ended. Output arrives on `onData`; an empty message means the shell exited. |
| `termWrite` | `term: number`, `data: number[]` | `boolean` | app | Sends `data` to the session as typed input, waiting while the input buffer is full. `false` when the session has ended. |
| `termResize` | `term: number`, `cols: number`, `rows: number` | `boolean` | app | Sets the session's size. `false` when the session has ended. |
| `termAck` | `term: number`, `bytes: number` | `null` | app | The interface has processed `bytes` more bytes of output, so as much more may be sent. More than is outstanding counts as all of it. |
| `termClose` | `term: number` | `null` | app | Ends the session and everything its shell started. |

Output is not an event: it goes on the channel with flow control, and stops at 1 MiB unacknowledged
(`OUTPUT_WINDOW`) ([state-and-events.md](../architecture/state-and-events.md#events)). A size below
1 is taken as 1. `termAck` and `termClose` refuse a session that is not open: `That terminal is no
longer open.`

## Settings and misc

`src-tauri/src/commands/misc.rs`, `updates.rs` and `lib.rs`. Each setting, its default and its range are on
[settings.md](settings.md).

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `appVersion` | | `string` | read | The app's version, as built. |
| `settingsGet` | | `Settings` | read | The theme, the graph's commit limit, whether merges fast-forward, the pull mode, the auto fetch interval and whether conflicts are resolved automatically. |
| `settingsSetTheme` | `theme: Theme` | `null` | app | Saves the theme and gives the window's own appearance the same theme. |
| `settingsSetGraphCommitLimit` | `limit: number` | `null` | app | Saves the most commits a graph loads and restarts each open tab's graph with it, one generation later. |
| `settingsSetMergeFastForward` | `on: boolean` | `null` | app | Saves whether a merge fast-forwards when it can. The next merge and forecast read it from the app's state. |
| `settingsSetPullMode` | `mode: PullMode` | `null` | app | Saves how a pull joins the upstream when the person does not choose. |
| `settingsSetAutoResolveConflicts` | `on: boolean` | `null` | app | Saves whether the conflicted files of an operation the app ran are resolved automatically when it stops. The interface reads it through `settingsGet` at each stop; no command takes it. |
| `settingsSetAutoFetchSeconds` | `seconds: number` | `number` | app | Saves the time between background fetches (0: off; anything else kept from 10 to 3600) and returns the value saved. The timer uses it at once. |
| `shellEnvFallback` | | `string` or `null` | read | Waits for the login shell's environment lookup, then says why Git runs with the environment GitPerseus was started with instead; `null` when it does not, or when Git was not found. |
| `promptHelperMissing` | | `string` or `null` | read | Why Git cannot ask for a password or passphrase in this run; `null` when prompts work. |
| `previewTemplates` | | `PreviewTemplate[]` | read | The Git command template of each write variant, for the interface's previews. |
| `oplogList` | | `OpLogEntry[]` | read | The kept operation log entries, oldest first. New ones arrive as `OpLogAdded`. |
| `settingsSetAutoUpdate` | `on: boolean` | `null` | app | Saves whether updates install automatically; also the answer to the first start's question. |
| `updateCheck` | | `UpdateFound` or `null` | GitHub | Asks the project's GitHub release for a newer version (`src-tauri/src/updates.rs`); `null` when there is none, and always in a debug build or a measurement run. |
| `updateDownload` | | `null` | GitHub | Downloads the update found last and checks its signature, to be installed when the app quits or by `updateInstall`. |
| `updateInstall` | | `null` | GitHub | Installs the update found last now (downloading it first when needed) and starts the new version. |

The settings commands write the settings file at once, while the session lock is held; a failed
write fails the command and changes nothing. Setting a value equal to the saved one writes nothing.
In measurement mode they are kept for the run only
([state-and-events.md](../architecture/state-and-events.md#the-settings-and-how-they-are-saved)).
`settingsSetGraphCommitLimit` refuses a limit outside 100 to 100,000: `The number of commits loaded
must be from 100 to 100,000.` `settingsSetAutoFetchSeconds` brings a value into its range instead of
refusing it.

## Measurement

`src-tauri/src/measure.rs`. These two exist for the speed scripts' measurement mode (`GitPerseus
--measure <out.json> …`). They are compiled into every build and registered like the others; they
do something only when the app was started with `--measure`. No command is behind a Cargo feature
or a `cfg` attribute.

| Command | Arguments | Returns | Kind | What it does |
| --- | --- | --- | --- | --- |
| `measureMark` | `name: MeasureMark`, `extra: ScrollStats?`, `durationMs: number?` | `void` | app | Records a measurement mark (`FirstFrame`, `FirstGraphRows`, `ScrollDone`, `DiffShown`, `StageShown`). Outside measurement mode it does nothing. In measurement mode each mark rewrites the results file; the mark that completes the run, or one that arrives without its data (an error), ends the app with code 0 or 1, unless `--stay-open` was given. |
| `measureConfig` | | `MeasureConfig` | read | What measurement mode asks of the interface: `active`, `scroll` and `stage`, each false outside measurement mode. |

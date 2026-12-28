# The reads

Everything the app shows about a repository, apart from the commit graph ([graph.md](graph.md)),
comes from `crates/core/src/read/`. This page takes each read in turn: what it asks of Git or reads
itself, what it caps, and what it keeps between calls.

## Rules every read keeps

The module comment of `crates/core/src/read/mod.rs` sets the ground rules:

- Reads are made in-process with `gix`. Inside GitPerseus they never start a program the
  repository's configuration names: diffs clear every filter driver and use no text conversion or
  diff program, and the status of a repository that configures a filter driver is not read
  in-process at all.
- Four reads run `git` instead: `status::status` for a repository that configures a filter driver,
  `status::status_with_git`, the reference for the status tests and benchmark, and a file's history
  and blame (`history.rs`, `blame.rs`, see "File history and blame"). In the first, the driver's
  program does run, as Git runs it, under Git's own trust rules.
- No read changes the repository's data: the index, the references and the objects are never
  written. The one Git child a read starts (`git status`) runs with `GIT_OPTIONAL_LOCKS=0`, so it
  neither waits for nor blocks a write in progress. The one exception is the status read: once no
  operation is in progress, it removes the app's own leftover interactive-rebase folder in the git
  directory (`forget_leftover`, see "Status").

Every read takes its own `gix` handle with `Repo::gix_for_read` and drops it when it ends
(`crates/core/src/repo.rs`). The comment says why: the pack and index files a read maps are unmapped
with the handle, so no read leaves them resident. A read that looks up many objects uses one handle
for all of them. `Repo` itself keeps a `gix::ThreadSafeRepository` only for the options it was
opened with, never to read objects: its object store would keep every pack it loads mapped until
the repository closed.

Repository text (names, messages, paths) becomes a `String` through `lossy`: bytes that are not
valid UTF-8 are replaced, not rejected. A read that fails is an `Io` error (`read_error`).

In the command layer each read runs on a blocking thread with its own `Repo` clone; the session lock
is held only to look the repository up (`src-tauri/src/commands/read.rs`, `blocking`,
`off_thread`). See [layers.md](layers.md).

## References

`refs::list` (`refs.rs`), command `refs_list`. It answers `Refs`: HEAD, the local branches, remote
branches, tags, stashes, the configured remote names, the active remote, the upstream of an unborn
branch, every worktree, each remote's address, and the git flow settings.

What it reads:

- The references through `gix`. A ref file that cannot be read or decoded is skipped, as
  `git for-each-ref` does. A branch whose commit is missing is still listed by its stored id, so it
  can be seen and deleted. `origin/HEAD` and other symbolic remote refs are left out.
- Each local branch's upstream from the configuration (`upstream_settings`, `upstream_branch`,
  `validated_with`; see "Upstreams" below).
- Each branch's ahead and behind counts against its upstream, with `walk`: newest first from both
  tips, stopping once every queued commit is reachable from both sides and older than every commit
  counted, so only the commits since the two sides diverged are read. The branch list uses
  `WalkLimits::NONE`: no commit cap, and a commit missing in a shallow clone ends only its own path.
  A commit that cannot be read leaves that one branch at 0 and 0.
- The stash from the reflog of `refs/stash`, newest first.
- The worktrees (`worktrees::read`), the remote addresses (`remote_addresses`, from the
  configuration snapshot the read already holds) and the git flow keys (`flow::read`).

What it caps: nothing by count. The walk is bounded by where the two sides diverge.

What it keeps: a `revision_graph` caches decoded commits between branches within one call, using
the commit-graph file when the repository has one enabled. Nothing is kept between calls.

What it never sends: a remote's stored address as it is. `RemoteAddress.address` has every part
that may hold a user name, a password or a token taken out; `holds_secret` says one was there,
never the secret or its length. A `branch.<name>.remote` value that names no configured remote is
never carried (it could hold a token). The rules are in [security.md](security.md).

When it runs: when the references panel mounts, and on every `RepoChanged` with `Refs`
(`RefsPanel.refresh`, `Workspace.tsx`). Only the newest answer is shown. The toolbar, the status
bar and the graph's marks read the workspace's copy and read nothing of their own.

## Status

`status::status` (`status.rs`), command `status`. It answers staged, unstaged and conflicted files,
the operation in progress (`in_progress`) and how far a stopped rebase has come (`rebase_step`).

It has two routes (`StatusRoute`), chosen on one handle that reads the configuration once:

- `InProcess` (`status_with_gix`) when no configuration scope names a filter driver
  (`filter.<name>.clean`, `smudge` or `process`). Untracked folders are collapsed, ignored files
  left out, renames detected between HEAD and the index, to match `git status`. The index is never
  written. The search for untracked files runs as directory walks at once, while `STAT_THREADS` = 8
  threads compare tracked files with the index (`walk_groups`):
  - The top-level folders are put in at most `WALKERS` = 6 groups of similar size (counted in
    tracked files), each walked with literal pathspecs; the loose files (at the top level and in
    split folders) form one more group.
  - A folder holding more than twice its share is split into its own entries, largest first.
  - The pathspec lists hold at most `MAX_PATTERNS` = 256 entries in all, because every pathspec is
    matched against every entry a walk visits. A top level with more entries is walked whole by
    one walk, and a split that would pass the limit is not made.
- `Git` when a filter driver is configured. Reading the working tree in-process would run the
  driver's program inside GitPerseus, so `git status --porcelain=v2 -z` reads it instead, with the
  environment `git` children get (the login shell's, where tools such as `git-lfs` are found) and
  Git's own trust rules. It is stopped after `GIT_STATUS_TIMEOUT` = 10 s.

An error's detail is redacted (`redacted`): it can hold Git's output or a filter's command, which
may name an address with credentials.

What it keeps: nothing between calls. When no operation is in progress it calls
`rebase_interactive::forget_leftover`, which removes the folder `<git dir>/perseus-rebase` if the
writer remembered one left by an app killed during an interactive rebase. That removal is the one
file change any read makes.

How calls are shared: status is asked for after every change event, so calls for one repository
overlap. `StatusRuns` (`SharedRuns<Status>` in `commands/read.rs`) lets at most one run at a time
per repository. Calls that arrive meanwhile wait and share the single run that starts when it ends,
so every caller gets a status read after its call was made, and no repository has more than one run
waiting. A panic in a run becomes "A repository read stopped unexpectedly." so the runs queued
behind it still end. The interface coalesces too ([state-and-events.md](state-and-events.md)).

Gate: `cargo bench -p perseus-core --bench status -- --gate` fails unless `status` takes under
150 ms (`GATE`, median of 15 timed runs) on the 50,000-file fixture (`target/fixtures/tree`, 200
files modified).

## Diff

`diff::commit_file` (command `diff_commit_file`) and `diff::worktree_file` (command
`diff_worktree_file`), in `diff.rs`. One file's changes as hunks of lines, with `CONTEXT` = 3
unchanged lines around each change, as `git diff`.

- `commit_file` diffs a commit's file against its first parent (against nothing for a root commit
  or the boundary of a shallow clone). When the path is new in the commit, its rename source is
  found as the commit's file list finds it (see "Renames").
- `worktree_file` diffs HEAD against the index (`Staged`) or the index against the working tree
  (`Unstaged`). Working-tree content is converted as `git add` would, built-in line-ending and
  working-tree-encoding handling only. A symbolic link diffs as the text of its target and is never
  followed. An untracked file diffs as all added; a conflicted path is `Conflicted` with no hunks.

What it never runs: `git`, or any filter, text conversion or diff program named by the
configuration or attributes.

What it caps, so binary, enormous or hostile content returns promptly:

| Constant | Value | Effect |
| --- | --- | --- |
| `MAX_DIFF_BYTES` | 8 MiB | a larger side is not read: `DiffBody::TooLarge` |
| `MAX_DIFF_INPUT_LINES` | 200,000 | a side with more lines is not line-diffed: `TooLarge` (the line diff's worst case grows faster than linearly) |
| `MAX_DIFF_LINES` | 20,000 | lines returned across all hunks; beyond it `truncated` is set |
| `MAX_LINE_CHARS` | 5,000 | a longer line keeps this many characters and an ellipsis |
| `BINARY_PROBE_BYTES` | 8,000 | content is binary when a NUL byte appears this early, as Git decides |

A diff carries a `stamp` of what it compared. The line staging commands refuse when the file has
changed since (`stage_lines` takes the stamp; see [writes.md](writes.md)).

What it keeps: the rename cache below, nothing else.

Gate: `cargo bench -p perseus-core --bench diff -- --gate` fails unless `commit_file` on the
2,000-line change of the commit tagged `fixture/diff-2000` takes under 80 ms (`GATE`, median of
20 runs). The app is held to a 2,000-line diff shown in under 150 ms by `scripts/measure-scroll.sh`
(`diff_ms`).

## Renames

`renames::find` (`renames.rs`) pairs the files a commit deleted with the files it added. Both the
commit's file list (`commits::details`) and a commit's file diff use it, so they agree.

- Exact renames (the same content under a new path) are always found.
- Renames with edits are found at Git's default 50% similarity (`MIN_SIMILARITY_PERCENT`), regular
  files only (a symbolic link is matched exactly, as Git does), a CR before a LF not counted in
  text. Content is compared in chunks that end at a
  newline or after `CHUNK_BYTES` = 64 bytes, as Git does.
- The similarity search runs only while the work stays small. Each blob compared must be at most
  `MAX_DIFF_BYTES` by its object header. A commit whose remaining candidates exceed
  `MAX_RENAME_PAIRS` = 10,000 added × deleted pairs, `MAX_RENAME_BYTES` = 16 MiB of blobs, or
  `MAX_RENAME_LOOKUPS` = 4,000,000 chunk lookups gets no similarity search: its files stay Added
  and Deleted.

`commits::details` turns off `gix`'s own rewrite tracking for this reason: it compares every added
and deleted file in the commit.

What it keeps: one commit's renames, in the static `LAST`, so a click on one of its added files
does not search again what the file list just found. The key is the repository's common directory,
the commit's tree and its first parent's tree (not the commit id, so a replaced parent changes the
key). A new commit's renames replace it. Renames taking more than `MAX_KEPT_RENAME_BYTES` = 256 KiB
are not kept and are found again on each read.

## Commit details

`commits::details` (`commits.rs`), command `commit_details`: one commit's message (decoded lossily),
author, committer, author time, parents, and the files changed against its first parent, sorted by
path, renames paired as above. `commits::head_oid` (command `head_oid`) is one look at HEAD.

Both take a full 40-character id. Nothing is kept but the rename cache.

## Files

`file::file_text` (`file.rs`), command `file_read`: a working-tree file's text for the conflict
editor, exactly as on disk (line endings kept), so writing the edited text back changes only what
was edited.

It reads as the diff reader reads: no symbolic link followed anywhere on the way, no blocking on a
special file, and within `MAX_DIFF_BYTES`. It refuses, with an `Io` error that says why, a symbolic
link, a folder, anything not a regular file, a missing file, a file over the limit, binary content
(Git's test), and text that is not valid UTF-8, which is never decoded lossily: saving a lossy copy
would corrupt the file.

`conflict_sides::conflict_sides` (command `conflict_sides`) reads the two sides of a conflicted file
from the index and the object store, no filter or conversion. It acts on `path` only when it is,
byte for byte, a path the index lists as conflicted when read now; otherwise nothing else is read.
Each side is bounded by `MAX_DIFF_BYTES`, checked in the object's header before it is decoded.

`merge_tool::merge_tool` (command `merge_tool_name`) reads `merge.tool` fresh each call and gives it
only when it has the strict shape of a tool name.

## Upstreams

`upstream.rs`: a local branch's upstream, validated before any of it is used, and the remote a
branch's pull requests and first push default to (`home_remote`). Read in-process from the
configuration, never by a Git command.

`branch.<b>.remote` and `branch.<b>.merge` are untrusted input:

- The remote counts only when it is, byte for byte, the name of a configured remote that may reach
  Git (`is_usable_remote`: not empty, not starting with `-`, not `.`), or exactly `.` for an
  upstream in this repository.
- The merge value counts only when it is `refs/heads/NAME` with a valid NAME, set once.
- Anything else means "no upstream", and nothing of the raw values is returned.

The references read, the push and the pull decide from the same functions, so the panel shows what
a push or a pull will do. Nothing is kept between calls.

## Worktrees

`worktrees::list` (`worktrees.rs`): every worktree of the repository, read in-process from a
listing of `<common dir>/worktrees` and a few small files per worktree. No Git process is started.
The main worktree comes first (none for a bare main repository), then the linked ones by folder
name, then by path. A linked worktree whose record cannot be read is left out, as
`git worktree list` leaves it out.

`worktrees::holding` is the one way the core knows where a branch is checked out: a worktree whose
HEAD is on it, or where a rebase in progress is rebasing it (Git counts it as checked out there
too).

The worktrees are part of every references read. The watcher counts a change to a worktree record
as a `Refs` change ([watcher.md](watcher.md)). Nothing is kept between calls.

## Pull request facts

`pull_request.rs`: what the pull request dialog opens with, "everything Git knows, in one read of
the repository". No `git` process, no request to GitHub, no write turn.

- `pr_context` answers `PrPrepare`: the current branch, the remote it pushes to, the branch a push
  goes to there (decided by the push's own rule, `push_destination`, so the dialog says what its
  push does), how the branch stands against it (`Standing`), the remote's branches to target, a
  preset target and a preset title.
- The owner and repository come only from the address of the remote the branch pushes to, through
  the check a remote is added with (`github_repo_of`). No address leaves this read.
- `pr_head` is the small read: the same rules, without counting commits, listing branches or
  reading a commit.

What it caps: the preset title to `MAX_TITLE_CHARS` = 256 characters, on one line without control
characters. The preset target is what `refs/remotes/REMOTE/HEAD` names, else the first of `main`,
`master`, `develop` (`USUAL_TARGETS`) that is listed. The standing uses `walk` with no limit.

What it keeps: nothing. What the pull request commands keep in memory is in
[state-and-events.md](state-and-events.md); the requests to GitHub are in [github.md](github.md).

## The forecast

`forecast::forecast` (`forecast.rs`), command `forecast`: what a merge, rebase, cherry-pick, revert
or reset of a reference or commit would do to the current branch, worked out in-process from the
commit graph and the configuration. No `git` is run; nothing is written.

It answers a `Forecast`: `Nothing`, `Moves`, `Adds`, `Copies`, `Moot` or `Unknown`. It rests on the
same `walk` as the branch counts, here bounded by `WALK_LIMIT` = 10,000 commits and giving up at the
edge of a shallow clone. Like those counts it trusts commit dates: in a history whose dates run
backwards a count can be off.

It is `Unknown` in these cases:

- the current branch has no commit;
- a merge, rebase, cherry-pick or revert is stopped half way;
- the walk gave up (past `WALK_LIMIT`, or at the edge of a shallow clone);
- a merge of two histories that share no commit (Git refuses it);
- a merge when `branch.<name>.mergeoptions` is set for the current branch, or when
  `merge.verifySignatures` is true or cannot be read;
- a merge that would move the branch to a tag not stored in its own place, when fast-forward is
  allowed (Git makes a merge commit there);
- a rebase whose branch has merges ahead and nothing behind, when `rebase.rebaseMerges` is set to
  anything but a false value.

A merge is forecast as the settings say it runs: the command passes `AppState::fast_forward()`, the
one source for both the forecast and the merge, "so the preview and the result cannot disagree".
`merge.ff` is not read: the app's merge passes `--no-ff` or `--ff`.

Gate: `cargo bench -p perseus-core --bench forecast -- --gate` fails unless a merge 50 first-parent
steps below HEAD takes under 5 ms (`NEAR_MS`) and a merge and a cherry-pick of the root commit
(past the walk's limit) each take under 50 ms (`FAR_MS`), medians of 21 calls on the 100,000-commit
fixture.

## File history and blame

`history::file_history` (`history.rs`, command `file_history`) and `blame::blame` (`blame.rs`,
command `blame_file`) read through Git itself, because `--follow` and blame are Git's own
algorithms. Each is planned in-process (`plan_history`, `plan_blame`), run (`GitJob::run` in
`git_read.rs`) and parsed (`finish`); the app plans and parses through `blocking`. The run uses
the app's `GitRunner` (the writes' runner, `write/runner.rs`), set up by `git_read::guard`:

- unlogged (nothing reaches the operation log), prompts refused, no hooks or pager, the runner's
  environment and config guards, plus `-c core.fsmonitor=false -c log.showSignature=false
  -c protocol.allow=never`, `GIT_OPTIONAL_LOCKS=0`, `GIT_NO_LAZY_FETCH=1`, `GIT_ALLOW_PROTOCOL`
  set empty, and `--literal-pathspecs`;
- no network: in a partial clone Git would fetch a missing object from the promisor remote,
  running the repository's `remote.*.uploadpack` or `core.sshCommand`. `GIT_NO_LAZY_FETCH`
  stops the fetch (Git 2.44 and later); `protocol.allow=never` refuses every transport on older
  Git, and `GIT_ALLOW_PROTOCOL` is set empty because an inherited value would override that
  setting. A run that fails in a partial clone (`is_partial_clone`: `extensions.partialClone`
  or a `remote.<name>.promisor`) is taken as most likely an object missing here: the history
  answers `HISTORY_NOT_HERE` ("… may not be on this computer"), with Git's reason, redacted as
  every failure's detail is, as its detail; blame answers `Refused(PartialClone)`;
- an output limit (`GitCmd::max_stdout`, off for every other caller): past it the runner ends
  Git as a cancel does and answers `stdout_cut`. A history page may print 16 MiB plus 2 KiB per
  record listed (`page_output_limit`, about 114 MiB at the cap), blame `MAX_OUTPUT` = 64 MiB;
  past it the history answers `HISTORY_TOO_LARGE`, blame `Refused(TooMuchOutput)`;
- the path checked with `check_relative`, put in Git's form once (`platform::git_path_form`:
  `\` is a separator on Windows only), and only after `--`;
- a commit id accepted only as 40 or 64 lowercase hex digits (`is_full_oid`), else resolved from
  HEAD by `head_oid`;
- a failure's detail redacted by the runner; a cancel (`CancelToken`) kills the child.

The history, newest first, `PAGE` = 200 commits a page:

```
git --literal-pathspecs log --follow -z --no-color --no-decorate --no-show-signature --no-mailmap
    --no-ext-diff --no-textconv --encoding=UTF-8 --format=%H%x00%at%x00%an%x00%ae%x00%s%x00
    --name-status -n<skip+201> <start> -- <path>
```

`--skip` cannot be used: with `--follow`, Git loses a rename it skips over. Each page walks again
from the first page's `start` and drops the first `skip` commits, so page k costs O(k), and the
whole list O(k²), up to the cap `MAX_HISTORY` = 50,000 commits (`capped`). That cost is accepted.
`parse_log` is strict: a record that is not the expected fields is an error, not a guess.
`--encoding=UTF-8` keeps a repository's `i18n.logOutputEncoding` from changing the output. An
author time past the year 9999 is kept as its last second (`MAX_TIME`).

Blame, of a commit's file, or of the index's or the working tree's version given on stdin:

```
git --literal-pathspecs blame --incremental --no-textconv --no-ignore-revs-file --encoding=UTF-8 <oid> -- <path>
git --literal-pathspecs blame --incremental --no-textconv --no-ignore-revs-file --encoding=UTF-8 --contents - -- <path>
```

The content is read in-process first, as the diff reads it, and refused (`BlameAnswer::Refused`)
when it is over `MAX_DIFF_BYTES` (by the object header), binary, over `MAX_DIFF_INPUT_LINES`
lines, or not a file. For the index and the working tree it is also refused (`Filtered`) when a
filter driver applies to the path (`diff::filter_driver_applies`): Git would run the driver on
stdin as on a file. The bytes checked are the bytes blamed: they reach Git on stdin, so a file
changed on disk meanwhile is not read again. A path not in HEAD (a new file, an uncommitted
rename) is all "not committed" without running Git; an empty file has no blocks.
`parse_incremental` checks every number and id, needs the author, time and summary the first
time a commit appears, and requires the entries to cover lines 1 to the line count exactly once.
`-w` is not passed. `--no-ignore-revs-file` keeps a configured `blame.ignoreRevsFile` from
changing (or failing) the answer.

The tests in `crates/core/tests/it/file_history.rs` pin each guard with marker scripts (Unix):
a partial clone whose `uploadpack` and `core.sshCommand` would run, textconv, `diff.external`,
`diff.<driver>.command`, `core.fsmonitor`, `gpg.program` with `log.showSignature`, pagers,
filter drivers, `blame.ignoreRevsFile`, and `i18n.logOutputEncoding`. On Windows the same
settings are pinned by `git_read`'s unit test, and a partial clone is blamed where its objects
are present.

What it keeps: nothing. In the app, `ReadLanes` (`commands/file_history.rs`) holds one running
read per repository and lane (history, blame): a new request cancels the older one, and
`read_cancel` cancels only the request whose `ask` number the interface names. The interface
reads a working-tree blame again when HEAD's commit changes (`BlameSource.head`).

Measured on 20,000 lines last changed by 500 commits (test
`speed_on_a_20000_line_file_of_500_commits` in `crates/core/tests/it/file_history.rs`, ignored by
default; debug build, 2026-12-27, Apple silicon): a history page about 12–14 ms; blame about
312–317 ms, of which `git blame --incremental` itself takes about 290 ms (14,897 blocks).

## The other reads

- `rebase_list.rs` (commands `rebase_list`, `rebase_starts`): the commits an interactive rebase
  would rewrite, read on demand for its dialog without the write turn. At most `MAX_COMMITS` = 200;
  a merge in the range, a detached HEAD, a commit not on the current branch and an operation in
  progress are refused in the app's own words. The write looks again inside its write turn.
- `flow.rs`: git flow's `gitflow.*` settings, read in-process, every scope, last value winning.
  Part of the references read.

## Rules a change must keep

- A read writes no index, reference or object and takes no write turn. Its one file change is
  the status read's `forget_leftover`.
- Inside GitPerseus, a read starts no program the repository names. The `git status` route is the one
  place such a program runs, inside Git.
- Every read over history is bounded: by a cap here, or, for the branch counts and the pull request
  standing, by where the two histories diverge, which has no cap. The status reads the whole
  working tree; only its `git status` route has a time limit. A new read over history needs a
  limit and a test that shows it.
- A cache is keyed by what it was computed from, and bounded in size. Today there is one: the
  renames of one commit.
- A path from the interface is checked with `check_relative` before anything is read (diffs,
  conflict sides, file text, history, blame); `file_text` also checks `resolve_inside`.
- A read that runs `git` goes through `git_read::run`: no other way of starting Git.

# How the app changes a repository

Everything that changes a repository runs the real `git` program through
`crates/core/src/write/`. There is no second path: the interface asks for a write through its
write gate (see [interface.md](interface.md)), the command layer calls one public method of
`RepoWriter`, and that method runs Git through the repository's queue and the shared runner.
Reads do not take the write turn or use the runner; the status read starts its own `git status`
(see [reads.md](reads.md)).

This page covers the queue, the runner, the environment of each Git process the runner starts,
progress and cancelling, previews before a write, each family of write, and the operation log. The
undo engine that wraps the writes that are steps is on [undo.md](undo.md). The rules these pieces
keep are listed with their reasons on [security.md](security.md).

## The queue: one write at a time

`crates/core/src/write/queue.rs` holds `RepoWriter`, one per open repository tab. Its
module comment states the rule: commands run one at a time, in the order they arrived.

- `RepoWriter::turn` waits for the repository's write turn and returns a `WriteTurn`.
  The turn is held until the `WriteTurn` is dropped: also on an error, a panic or a
  dropped future.
- The turn is a fair `tokio::sync::Mutex<()>`, so turns are taken in arrival order.
  It is never poisoned, so a command that panics frees the queue as it unwinds.
- Why one at a time: a write is never one command. It is checks, a command, and the
  reading of the result. The `WriteTurn` comment says they "happen with no other write in
  between". The family modules repeat it, for example `history_ops.rs`: "Each method
  holds one write turn for its checks, its command and the reading of its outcome, so no
  other write can change the repository in between."
- While a turn is held, run commands through `WriteTurn::run`. Calling `RepoWriter::run`
  or `RepoWriter::turn` from the task that holds a turn would wait for that same turn
  forever. Debug builds panic instead (`RepoWriter::assert_not_holding`).
- `RepoWriter::try_idle_turn` gives the turn only when no write holds it. It is for a
  short look that must not run while a write's command may be changing what is looked at.
- The background fetch takes the turn through `RepoWriter::try_background_turn`: only
  when no write holds it or waits for it. A write that asks for the turn while the fetch
  holds it cancels the fetch's token (`RepoWriter::want`), so the write goes ahead.
- `RepoWriter::new` creates the repository's `Steps` (the undo timeline), sweeps undo
  folders left by processes that have ended, and tidies a folder a killed interactive
  rebase left (`rebase_interactive::tidy_at_open`). Dropping the writer (the tab closed)
  removes this writer's own undo folder.

Rule for a change: a write takes the turn once, does every check that decides what it
will do inside that turn, and only then runs Git. A check made before the turn is taken
may be repeated, never replaced.

## The runner

`crates/core/src/write/runner.rs` holds `GitRunner`, shared by every repository's queue.
Its module comment: one `git` command, an explicit argument vector and working directory,
never a shell; a fixed environment so no prompt or editor can open; cancellable, ending
every process the command started; logged in the operation log.

A command is a `GitCmd`. Its fields that matter when changing a write:

| Field | What it does |
| --- | --- |
| `args` | The arguments after `git`. Never joined into a shell line. |
| `stdin` | Bytes written to standard input, which is then closed. |
| `ok_codes` | Exit codes that count as success; `[0]` by default. |
| `on_stderr_line` | Called with each line of standard error; `\r` also ends a line. |
| `extra_env` | Variables set last, over the required ones. |
| `hold_gc` | Turns automatic gc and maintenance off through `GIT_CONFIG_COUNT`. |
| `config` | Settings for this command only, through `GIT_CONFIG_COUNT`. |
| `hide_subjects` | Passes Git's output through `without_subjects` before it is logged or shown. |
| `prompts` | `Prompts::Ask` (the person answers) or `Prompts::Refuse` (nobody does). |
| `unlogged` | The runner records nothing; the caller logs the command itself, if at all. |
| `remote_addresses` | The addresses the command contacts, for choosing the app's SSH key. |
| `log_output_as` | What the log records as the output, in place of what was printed. |
| `log_command_as` | What the log records as the command, for an argument that may hold a secret. |
| `env_remove` | Inherited variables the command does not get (`*` ends a prefix). |
| `sign_in` | The run is answered by the GitHub sign-in (set only by `NetPlan::apply`). |
| `sign_in_notice` | A notice raised before a foreground run (set only by `NetPlan::apply`). |

`GitRunner::run` returns a `GitOutput` or a `CoreError`:

- `GitFailed`, with standard error (redacted) in `detail`, when the exit code is not in
  `ok_codes`.
- `PromptRefused` when a credential prompt of the command was cancelled or timed out:
  `git <subcommand> stopped: the credential prompt was cancelled or not answered in time.`
- `SignInFailed` with `SIGN_IN_FAILED` and nothing of Git's, for a sign-in run whose first
  question was refused, or that was answered and then failed with Git's own `fatal:` line
  on exit 128 holding `Authentication failed` or `returned error: 403`
  (`sign_in_rejected`).
- `GitFailed` with `PUSH_DENIED` and nothing of Git's, for an answered sign-in push that
  GitHub refused for want of permission (`permission_denied`).
- `Cancelled` (`The Git command was cancelled.`) when the token fires first.
- `Io` when `git` cannot start: `The repository folder <path> no longer exists.` or
  `Could not run <git>.`

`GitOutput::stdout` is never cut, since callers parse it. `GitOutput::stderr` keeps at most
the first 256 KiB and the last 768 KiB, with one note where the middle was cut
(`CappedBytes`). The cut drops the partial lines on both sides, so a secret or an address
is kept whole or not at all, and redaction sees the whole of it. Both fields are Git's raw
output, not redacted: pass them through `RepoWriter::redact` before showing, logging or
emitting them.

`failure_message` builds the one-line summary of a failure. For a held index lock it says:
`Git could not lock the index: the file index.lock exists. Another Git process may be
running in this repository; if none is, delete index.lock and try again.` Otherwise it
quotes Git's first `fatal:` or `error:` line, else the last non-empty line of standard error
(which may be a hook's), as `git <sub> failed: <line>`. With no line at all it says `git <sub>
failed with exit code <n>.` or `git <sub> ended without an exit code.`

### Operations' futures are boxed

A future is built, and moved, on the stack before an executor puts it on the heap, and Tauri
starts a command's future on the thread that delivered the call: on Windows the main thread,
whose stack is 1 MiB unless the link says otherwise. Nested inline, the operations' futures
added up: `GitRunner::run` alone holds the child's pipes and an 8 KiB read buffer (about 11 KB),
every step held its body's future and its records (27 KB and more), and a command held the
step's future once per layer it passed through (96 KB, and 290 KB for Tauri's wrapper of it, in
a debug build). The 0.2.2 release overflowed the main thread on Windows this way. So three
places box what they run, once each: `GitRunner::run` (one allocation per Git process),
`RepoWriter::run_step`, which every step and so every operation goes through (one per step),
and the app's `AppState::run_as_op` (one per operation). What awaits them holds a pointer. The
workspace denies clippy's `large_futures`, so an awaited future over 16 KB fails the check (see
`docs/develop/checks.md`); box a new big future where it is made rather than where it is awaited.

## The environment of a Git process the runner starts

The environment comes from `crates/core/src/write/env.rs`: `EnvSource::start` asks the
person's login shell for its environment once, on a thread of its own, and gives up after
`LOOKUP_TIMEOUT` (5 seconds). Why the login shell: hooks and tools installed for the shell
must be found. When the lookup fails, the environment GitPerseus was started with is used, and
the operation log says so once (`GitRunner::log_env_fallback`):
`Could not read the login shell environment: <reason>` followed by
`Git commands run with the inherited environment instead, so hooks and tools installed for
the shell may not be found.` The variables `PWD`, `OLDPWD`, `SHLVL` and `_` describe the
lookup shell's own session and are removed (`SHELL_SESSION_VARS`).

`child_env` in `runner.rs` builds what each child gets, in this order. The child starts
from an empty environment (`env_clear`), so nothing else reaches it.

1. The source environment, less:
   - `REDIRECT_VARS`: `GIT_CONFIG`, `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`,
     `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_COMMON_DIR`,
     `GIT_NAMESPACE`. They would point Git at another repository, index, object store or
     configuration file.
   - `TRACE_VARS`: every `GIT_TRACE*` and `GIT_CURL_VERBOSE`. A trace writes the command's
     arguments (and a sign-in's `Authorization` header) to standard error, which the log
     keeps and an error shows.
   - `GIT_CHILD_VARS`: `GIT_CONFIG_PARAMETERS`, `GIT_EXEC_PATH`, `GIT_QUARANTINE_PATH`,
     `GIT_PREFIX`, `GIT_REFLOG_ACTION`. Git sets them for its own children; inherited when
     GitPerseus is started from inside a hook or alias, they would change what Git does.
   - `LC_ALL`, which would override `LC_MESSAGES`. Its value is kept as `LANG`, so its
     choice still holds for everything else.
   - `PERSEUS_ASKPASS_SOCK` and `PERSEUS_ASKPASS_TOKEN`, so an inherited prompt socket or
     token is never used.
   - Each variable the command's `env_remove` names.
2. The required variables: `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS` and `SSH_ASKPASS` (the
   prompt helper, or the program that answers nothing), `SSH_ASKPASS_REQUIRE=force`,
   `GIT_EDITOR=true`, `GIT_SEQUENCE_EDITOR=true`, `GIT_MERGE_AUTOEDIT=no`,
   `LC_MESSAGES=C`, and `GIT_TRACE2=0`, `GIT_TRACE2_EVENT=0`, `GIT_TRACE2_PERF=0` (which win
   over a `trace2.*Target` in the person's global or system file). Why: no prompt or editor
   can open, Git's messages are in English, which the parsers rely on, and no trace reaches
   standard error.
3. With `hold_gc`, `gc.auto=0` and `maintenance.auto=false`, then the command's `config`,
   then `submodule.recurse=false` for every command but `fetch`, `push`, `ls-remote` and
   `config` (see below), as `GIT_CONFIG_KEY_<n>` / `GIT_CONFIG_VALUE_<n>` numbered after
   the source's own `GIT_CONFIG_COUNT` settings. Why the environment and not `-c`: the command
   as logged does not change.
4. The prompt socket and the run's prompt token.
5. The command's `extra_env`. `GitRunner::run` puts the one `GIT_SSH_COMMAND` the app sets
   at its front, so the command's own variables win.

### No command reaches into a submodule

A GitPerseus action never changes files inside a submodule's working tree because of
`submodule.recurse`. With `submodule.recurse=true` in the person's configuration, Git makes the
commands that write the working tree write inside each submodule too: a `switch` puts back a
file edited there, a `merge --abort` or `cherry-pick --abort` does the same, a `restore` of the
submodule's entry also empties the submodule's index. GitPerseus's questions never name a file
inside a submodule and its undo keeps no copy of one, so that work would be lost for good.

The rule lives in the runner, not at each call site: `command_config` (`runner.rs`) gives every
command `submodule.recurse=false`, after the command's own `config` so it holds over a setting
there and in every configuration file, except the subcommands in `KEEPS_SUBMODULE_RECURSE`:
`fetch`, `push`, `ls-remote` and `config`. None of them writes a working tree, and the setting
is the person's to keep there: an explicit `false` on a fetch would also turn off Git's
on-demand fetching of the submodule commits that new superproject commits record, and `git
config` would read the runner's value back as the person's. `clone` is not on the list: it
writes a working tree, and Git's clone does not read `submodule.recurse`, so the value it gets
changes nothing. A `-c submodule.recurse=…` (or `--config-env[=| ]submodule.recurse=…`) in a
command's own arguments would win over the environment, since Git reads those later:
`GitRunner::run` refuses such a command as an internal error before anything runs
(`sets_submodule_recurse`), so no caller can override the rule. It is looked for among all of
Git's options before the subcommand, also after one that takes its value as the next argument
(`-C`, `--git-dir`, `--work-tree`, `--namespace`, `--shallow-file`, `--attr-source`, as Git
2.54's `handle_options` lists them); a leading option not on Git's list (`--super-prefix`,
which Git 2.54 no longer has, among them) is refused too, since what follows it cannot be told. The subcommand's own arguments are
never looked at. The subcommand is found after `-c`,
`-C`, `--<option>=<value>` and the global options that take no value; behind any other option
it cannot be told and the command does not keep the setting, and a new command is covered
without anyone remembering it. The reads the runner starts to ask Git
about its configuration (`probe`, `probe_blocking`, the `core.sshCommand` question) get no
setting: they write nothing, and they must see the person's configuration as it is.

A pull is a fetch then a `merge` or `rebase`, two commands (`pull_in_turn`): its fetch keeps the
person's setting, so the submodules' new commits are fetched as before, and its merge or
rebase does not update the submodules' working trees. A fetch the GitHub sign-in answers is the
exception: it runs `--no-recurse-submodules` (`sign_in_plan`, `net.rs`) and fetches no submodule.
A person who relied on Git updating submodules runs `git submodule update` afterwards. A hard
reset and the undo commands also say `--no-recurse-submodules` themselves.

Git started by a hook inherits the environment, so for every Git command a hook runs
`submodule.recurse` is `false`: it does not recurse unless it asks with
`--recurse-submodules`, a hook that reads the setting (`git config --get submodule.recurse`)
reads `false`, and a `git push` the hook runs no longer checks or pushes submodules.
`git submodule update` in a hook still works.

After a step that moved HEAD, the step wrapper (`RepoWriter::run_step` and the join of a
continue, skip or abort, `steps/wrap.rs`) notes HEAD's two records. Once the write has freed
the repository's turn it starts a look of its own (a blocking task) and returns the write's
result without waiting for it; the look tells `RepoWriter::on_submodules_left_behind` which
submodules the move left behind (`steps/submodules.rs`): those checked out at another commit than HEAD's
new commit records and the index stages, where HEAD's old commit recorded another commit for
that path. Not told: a submodule the person moved themselves, recorded the same on both
sides, or whose own move is staged (an undo or a soft reset of the commit that recorded it);
a conflicted one; one never initialised here (no `.git` in its folder). A `.git` file that
points elsewhere is followed, read only. Not after a commit or an amend, whose recorded
commit is what the person staged. A write of several steps (`reset_to`) is looked at once,
from its first step's start to its last one's end. A rebase that stops and is then finished
is two writes and may say so twice. A move noted by a write that never told it (dropped or
panicked) is cleared when the next turn is taken. The look holds the listener weakly, so
nothing is told once the writer is gone, and the app drops a notice for a tab closed
meanwhile (`lib.rs`). The app relays it as `SubmodulesLeftBehind` and the interface raises
one information notice. Cost: with no `.gitmodules` in the working tree, one
look at the file system; otherwise one index read, two tree lookups and one submodule HEAD read
per submodule entry, all in-process (gix, each submodule opened isolated): no Git program, no
hook, no network. None of it holds the turn or delays the result: with 500 submodules left
behind a switch frees the turn and returns its result about 103 ms after it starts, where
both took about 410 ms with the look inside the turn; the notice follows about 300 ms later
(`turn_held_by_a_switch_leaving_500_submodules_behind`). A 40-switch timing in
a repository without submodules (300 files) showed no difference (median about 25 ms before,
23 ms after, within noise).

A discard of a submodule's entry, or of a path inside a submodule, is refused before any command
runs (`SUBMODULE_NOT_DISCARDED`, `index_ops.rs`, decided from the index read inside the write
turn): Git could only discard the entry by changing the files inside the submodule, and its
`clean` does not go inside one, so the discard would only seem to have happened. Staging the entry stages the submodule's commit and touches no file.

`GitRunner::ssh_command` decides that `GIT_SSH_COMMAND`. It sets `ssh`, then `-o BatchMode=yes` when
the command's prompts are refused, then the app's own key (`identity_option`) when the key is a
regular file and at least one of the command's addresses is a `github.com` SSH address by
`GithubRemote::parse`. The addresses are every fetch and push address of the remotes the command
names, and the option holds for every host the command contacts (see
[security.md](security.md#when-the-apps-key-is-offered)). It sets nothing for a command that
contacts no remote, and nothing when the person chose an SSH command of their own: `GIT_SSH_COMMAND`
or `GIT_SSH` in the environment, `core.sshCommand` in the command's arguments, or `core.sshCommand`
in the configuration Git reads there. That last one is asked of Git itself with one `git config
--get core.sshCommand` process. Why not in-process: the child runs with the login shell's
environment, whose `HOME`, `XDG_CONFIG_HOME`, `GIT_CONFIG_GLOBAL` or `GIT_CONFIG_NOSYSTEM` can name
other files than the app's own environment does. Any doubt leaves the person's setup as it is.

`platform::lead_own_group` makes each child lead a process group of its own, so a cancel
can end everything it started.

### Runs that talk to a server

`crates/core/src/write/net.rs` decides, just before the run and in the same turn, what a
fetch, push or clone is started with. Every such run is built as
`net_plan(…).await.apply(cmd)`. A plain plan leaves the command unchanged. An eligible plan
(the GitHub sign-in answers the run) carries settings placed last on the command line,
arguments placed before the command's `--`, variables removed from the environment
(`SIGN_IN_ENV_REMOVE`) and the sign-in mark. The conditions and why each exists are on
[github.md](github.md#when-the-token-answers-git).

Every run that talks to a server also runs with `-c protocol.ext.allow=never -c
protocol.fd.allow=never` (`NO_PROGRAM_TRANSPORTS`): clone, fetch (also inside a pull),
`pull_branch`, push and deleting a remote branch in `remote_ops`, `push_tag` in `tag_ops`, the
pull request fetch in `pull_ops`, and the background fetch. So neither a pasted address nor one
stored in a configuration can reach Git's program-running transports. The other commands in
`remote_ops` (`git remote add`, `git config`) do not carry it.

## Progress and cancelling

Fetch, pull, push and clone run with `--progress`. `crates/core/src/write/progress.rs`
reads each standard error line with `parse_line`. A line becomes a `Progress` only when its
phase is one Git itself prints (`Enumerating objects`, `Counting objects`, `Compressing
objects`, `Writing objects`, `Receiving objects`, `Resolving deltas`, `Unpacking objects`,
`Checking connectivity`, `Checking out files`, `Updating index flags`). The phase in the
result is the module's own text, never the line's, so nothing a server sends (`remote: …`)
reaches the interface unparsed. `Throttle` paces the updates to at most 10 a second
(`Throttle::INTERVAL`, 100 ms).

Before a line reaches `on_stderr_line`, the runner redacts it, since lines may become
events. A line longer than 64 KiB (`MAX_LINE_BYTES`) is not delivered at all: a piece of it
could end inside a secret that redaction would then miss.

Cancelling goes through a `CancelToken`:

- `queue::cancellable(cancel, write)` runs any write of a `RepoWriter` so that the token
  stops it. Waiting for the turn ends as `Cancelled`, and so does every command the turn
  runs. Writes started outside it cannot be cancelled, except fetch, pull and push, which
  take a token themselves.
- The command layer starts a write under an `op_id` with `AppState::run_as_op`
  (`src-tauri/src/state.rs`); the interface's `op_cancel` command fires that token.
  `AppState::cancel_all_ops` cancels every running operation at exit.
- When the token fires during a command, `ChildGuard::end_and_reap` ends the child's
  process group with `SIGTERM`, then `SIGKILL` after `platform::CHILD_TERM_GRACE`. The log
  entry reads `[cancelled: the command and everything it started were ended]`.
- A `ChildGuard` dropped before it is disarmed (a panic, an abandoned future) kills the
  whole group.
- After `git` exits, output is still read for one second (`DRAIN_AFTER_EXIT`), for a
  background process that inherited the pipes. The child is reaped only after that drain,
  so a cancel during it can still end what it left running.

## Before a write: previews and forecasts

Nothing in this section writes. Each is how the interface shows what a write will do before
the person presses it.

- **Command previews.** `crates/core/src/write/preview.rs` holds, per write variant
  (`PreviewKey`), the logged command as a template, with variable arguments as placeholders
  (`<branch>`, `<commit>`, `<paths>`). Every literal word the core passes is kept, safety
  flags included, so a preview, the receipt and the operation log show the same text. The
  one exception: a run the GitHub sign-in answers is logged with its extra `-c` settings,
  which the template leaves out. `tests/it/preview.rs` runs each variant and checks its logged
  command against its template with `preview::matches`. The step's main command is the
  first logged command that matches one of the kind's templates (`steps::spec::main_keys`).
- **Forecasts.** `crates/core/src/read/forecast.rs` works out what a merge, rebase,
  cherry-pick, revert or reset would do to the current branch, in-process, from the commit
  graph and the configuration. No `git` runs. The walk stops after `WALK_LIMIT` (10,000)
  commits and at the edge of a shallow clone; the answer is then `Unknown`.
- **Undo cover.** `RepoWriter::undo_cover` tells a confirmation whether the write it asks
  about will be undoable; a yes is remembered as a promise (see [undo.md](undo.md)).
- **Looks.** The removal dialogs take a look first: `remote_manage::look` and
  `worktree_ops::look`. The write takes the look again inside its turn and refuses with
  `STALE` when they differ. `RepoWriter::push_target` says where a push goes.

## The families of write

Every public write method of `RepoWriter` takes the repository's write turn, except `push_target`.
Each is a step, through `RepoWriter::step` (in `steps/wrap.rs`), which takes the turn, records what
the kind can change, runs the method, records again and files the step (see [undo.md](undo.md)). The
exceptions are listed in `steps/spec.rs`: `NOT_A_STEP` (`push_target`, `file_write`,
`background_fetch`) file no step; `file_write` and `background_fetch` take the turn, while
`push_target` is a read that takes no turn and runs no Git (`write/remote_ops.rs`). `FREE_FUNCTIONS`
(`clone`, `clone_with_start`, `net_plan`, `check_out_cloned`) have no repository turn. Every public
write method is in `STEPS` or one of these lists; `every_public_write_method_is_a_step_or_listed`
(`crates/core/tests/it/steps.rs`) fails when one is in none.

What every family shares: a name from the interface is checked before Git runs and passed
after `--`, after `--end-of-options`, or inside a full reference name, so no name can be
read as an option. Refusals marked "refused" below are `CoreError`s with the app's own
sentence, raised before Git runs.

### `branch_ops`

Creating, switching, renaming and deleting branches, detaching HEAD, and setting upstreams.

- Runs `git branch`, `git switch`, `git branch --move`, `git branch -d`/`-D`,
  `git branch --set-upstream-to=REMOTE/NAME -- BRANCH`, `git branch --unset-upstream`, and
  `git config --local --replace-all` for an upstream branch the next push makes.
- Checks first: a name starting with `-` is refused, and every name passes
  `git check-ref-format --branch`. A branch checked out in another worktree is refused in
  words before Git runs, for a switch to it or a delete of it.
- Nothing here discards local changes: Git refuses a switch that would overwrite them.
- Refusals: `There is no branch named "NAME".`, `There is no remote branch named "NAME".`,
  `NAME has no upstream to remove.`
- `match_upstreams` is decided inside the turn from what the core reads, never from the
  interface. When the named remote is not, byte for byte, the repository's only remote, or
  no branch matches, nothing is written and no step is filed.

### `commit_ops`

- Runs `git commit -F -` with the message on standard input; `--amend --allow-empty` for an
  amend. Hooks run as from the command line; the person's `commit.cleanup` applies.
- Refused before Git runs: an empty or whitespace-only message
  (`The commit message is empty; write a message first.`).
- After Git: `Nothing is staged to commit; stage changes first.`; a refusing hook gives
  `The commit was refused, most likely by a hook; see its output.` when Git printed no
  `fatal:` or `error:` line. `explain` replaces Git's message for a missing identity and adds
  the pinentry hint when signing could not ask for a passphrase.

### `index_ops` and `patch`

Staging, unstaging, staging single lines, and discarding.

- Paths are always literal (`GIT_LITERAL_PATHSPECS=1`): a file named `*.txt`, `:(top)x` or
  `--force` is that one file. Where the command can read them, paths go on standard input,
  NUL-separated (`--pathspec-from-file=- --pathspec-file-nul`), so any number fit.
  `git clean` cannot read standard input, so its paths go in groups of bounded size.
- `stage` runs `git add --all`; `unstage` runs `git restore --staged` (or `git reset` with
  no commits yet); `discard` runs `git restore --worktree` and `git clean -f -q`.
- `discard` checks every path first. If any is outside the repository, reached through a
  symbolic link or a file, neither tracked nor present, a tracked file that is now a folder,
  or a separate repository, nothing is discarded and the error names it.
- Line staging (`stage_lines`, `unstage_lines`) reads the file's diff in the turn, checks it
  is the one the lines were chosen from (`The file changed. Refresh and select again.`),
  builds the patch (`patch::build`) and proves it gives exactly the expected bytes. Then it
  runs `git apply --cached` and checks the index entry holds exactly the expected blob. If
  not, it puts the entry back and fails.

### `history_ops`

Merge, rebase, cherry-pick (one commit or a run), revert, reset.

- Whatever the interface names is resolved with `gix` and handed to Git as a reference
  name or a commit id, after `--end-of-options` (`revision_arg`): the short name only when
  exactly one of the names Git tries for it exists, else the full name (Git refuses to start
  a branch from an ambiguous name such as `origin/x` when a local branch `origin/x` and the
  remote branch `origin/x` both exist).
- Runs `git merge --no-ff|--ff --no-edit`, `git rebase`, `git cherry-pick`, `git revert`,
  `git reset --quiet --soft|--mixed|--hard --end-of-options <oid> --`; the hard reset adds
  `--no-recurse-submodules`, so it never changes the work inside a submodule, whatever
  `submodule.recurse` says (undo keeps no copy of a submodule's work).
- Checks first (`ensure_not_stopped`): `A <operation> is in progress. Continue or abort it
  first.` and `Some files have unresolved conflicts. Resolve them first.`
- Refusals: `There is no branch, tag or commit named "REV".`, `There is no commit <id> in
  this repository.`, and for a merge commit `Commit <id> is a merge commit. GitPerseus cannot
  <action> a merge commit, because that needs a choice of which parent to compare it with.`
  A run of cherry-picks needs at least two commits and holds at most `MAX_PICKS`.
- A hard reset is refused before Git runs when a tracked file was replaced on disk by a
  folder holding files, since Git would delete them
  (`refuse_folder_where_a_tracked_file_was`).

### `reset_ops`

`reset_to`: moves HEAD's branch to a commit after saving the work the move would lose, as a
`ResetPlan` says (`Keep { name }`, `Stash` or `Discard`). It is sent the branch and its commit as
the question showed them.

- One write turn holds every part. Each part is its own step, run with `run_step_in`
  (`steps/wrap.rs`), which records the step in the turn it is given and leaves the steps
  listener to the caller: a branch (`BranchCreate`, `Keep` only, `git branch --end-of-options
  NAME TIP`, at the tip the question saw), a stash when there are changes a stash saves
  (`StashSave`, the `stash_ops` body, message `Before resetting BRANCH to ID`), then the hard
  reset (`ResetHard`). ⌘Z walks back the reset, then the stash, then the branch, one step each.
- Every check runs inside the turn before the first part, outside any step, so a refusal files
  no step: full commit ids, `oid` a commit, HEAD on the branch sent at the commit sent; for
  `Keep` a name whose `/`-separated parts are at most 250 bytes each (`MAX_NAME_PART_BYTES`, in
  `check_created_branch_name`, which every write that makes a local branch uses; not the
  upstream, push or a switch to an existing branch), valid (`is_branch_name`, then `git check-ref-format`),
  that no branch, tag or remote branch has. For `Keep` and `Stash`: no stopped operation or
  conflicted file (a stash cannot hold one), no intent-to-add entry (Git cannot stash one), the
  folder check of a hard reset, and the ignored files in the way of the target's files
  (`work`: the untracked part of the hard-reset copy set, less what the status lists as
  untracked; a path under a folder the status lists as untracked as a whole is asked of `gix`'s
  exclude stack, it and the folders above it, up to `IN_THE_WAY_LIMIT` paths, past which Keep
  and Stash are refused) within what one step copies; where undo keeps no copies, any of them
  refuses. The look, this check and the reset's promised copy use this one enumeration.
- HEAD on no branch (a stopped rebase included) is refused: the interface does not offer the
  reset then, and the rebase is ended with Abort or Continue.
- The reset of `Keep` and `Stash` runs `git reset --quiet --hard --no-recurse-submodules`, as
  every hard reset does (changes inside submodules are left; a stash does not save them, so they
  do not count as something to stash), and is made as a promised write: its copy of what it overwrites is kept
  for undo, or it is refused and does not run. It is therefore never filed as a step that
  cannot be undone, except in a repository where undo keeps no copies at all.
- `Discard` is the hard reset as `reset` runs it, folder check included, and refuses nothing more
  than it but a HEAD not on the branch at the commit sent: it runs while an operation is stopped
  or files are conflicted, and clears them.
- Fixed sentences, no echo of an id or a name. When a part fails, the parts after it do not run;
  the error says in a fixed sentence what was done (`The new branch was created; the reset did
  not happen.`), read fresh after the part stopped: the new branch at the tip, a stash entry
  newer than the one read before the stash part, the branch at the target, and for `Keep` and
  `Stash` whether a file differs from HEAD (the tree was clean before the reset part: Git
  stopped part-way, `The reset may not have finished: some files were changed.`; the steps
  engine files that step with the rewritten files so undo restores them). A cancel that lands
  after the reset finished returns success. The error keeps the cause in its detail and its log
  entry. On success `reset_to` returns `ResetDone`, what was made, for the notice. A cancel after a part was
  done becomes `GitFailed` (the interface shows it) with `Cancelled.` first in the detail; one
  before any part stays `Cancelled`. A failure of the branch part is `The new branch could not
  be created. Nothing was changed.`, Git's words in the detail.
- The facts the interface shows first come from `read::forecast::reset_look`: a `gix` walk
  bounded by `WALK_LIMIT`, the index and the target's tree in-process, and the status as the
  changes panel reads it (with `git status` where the repository's configuration needs Git). No
  network.

### `stash_ops`

- Runs `git stash push --include-untracked`, `git stash apply|pop|drop stash@{index}`.
- An entry is chosen by its index and its commit id as last listed. Inside the turn,
  `stash@{index}` must still be that commit, so an entry saved meanwhile never makes the
  choice act on another entry: `There is no stash entry <n>.` or `The stash list changed.
  Refresh and try again.`
- `There are no local changes to stash.` when Git saved nothing.

### `tag_ops`

- `tag_create` makes an annotated tag with the message on standard input
  (`--cleanup=whitespace`). Refused before Git runs: a name that is not a tag name
  (`is_tag_name`), `Tag NAME exists already.`, `A tag needs a message.`, a target that
  leads to no commit.
- `push_tag` pushes `refs/tags/NAME` to the active remote, never forced. It is a Push step:
  it cannot be undone and ends undo for every step before it. A tag the remote refuses
  fails as `The remote refused tag NAME: ` and Git's words from its status line.

### `remote_ops`

Clone, fetch, pull, push, delete a remote branch, add a remote, choose the active remote.

- Fetch: `git fetch --prune --progress -- <name>`, one run per remote, each through
  `net_plan`. One remote failing does not stop the others.
- Pull: one step with two runs, the fetch then `git merge --ff`, `git merge --ff-only` or
  `git rebase` onto the upstream's remote-tracking branch. The mode is said to Git
  explicitly, so the person's `pull.rebase`, `pull.ff` and `merge.ff` do not decide.
  `pull_branch` of a branch not checked out fetches, compares, then moves the branch with
  `git update-ref --no-deref`, so its refusals are the core's own words.
- Push: `git push --progress --porcelain --no-follow-tags`. A forced push is always
  `--force-with-lease=<remote ref>:<lease>`, never `--force`. The push is planned afresh in
  the turn and refused when it differs from what was confirmed: `The push changed since you
  confirmed it. Push again to see what it does now.` `PushRejected` is read from Git's
  `--porcelain` status line, never from standard error, which the remote can write to.
- Inside the turn only the list of remotes is read with `git remote`. The rest of the
  configuration is read in-process from a handle opened anew in the turn
  (`Repo::gix_for_read`), so a setting changed since the repository was opened is seen.
- A remote name must be, byte for byte, one `git remote` lists (`listed_remote`). A name
  that could hold a secret (`may_hold_a_secret`) is not quoted in a refusal.
- `remote_add` accepts only an address `GithubRemote::parse` accepts, stored as it gives it.
  A name outside `is_remote_name` is refused with `That is not a valid remote name: use
  letters, digits, ".", "_" and "-".`, and a name already in use with `A remote named "NAME"
  already exists.`
- Clone: the address passes `check_clone_url` (see `clone_url` below). The destination must
  be the folder the picker returned (`AppState::check_clone_dest`). Two clones never share
  one folder (`CLONING`).

### `remote_manage`

Renaming a remote, changing its address, removing it.

- The name must be one `git remote` lists, must not start with `-`, and must be set up in
  the repository's own configuration file only.
- Rename refuses when Git would leave the branches where they are, and when branches
  already sit where they would go. Change of address accepts only what
  `GithubRemote::parse` accepts, and refuses a remote with more than one address. Removal
  is compared with the dialog's look, taken again in the turn, and refused with `STALE`:
  `The remote changed since you confirmed. Open the dialog again.`

### `worktree_ops`

- A worktree path from the interface is acted on only when it is, byte for byte, the path
  of a linked worktree listed in the same turn, never the main one's; otherwise `That worktree
  is no longer listed.` (`NOT_LISTED`).
- A new worktree's folder must be a full path, outside every worktree's working folder and
  the Git folder, missing or empty (`check_folder`): `Choose a folder outside the
  repository.`
- Removal refuses the worktree this tab shows (`This tab shows this worktree. Remove it
  from another tab.`), a locked one, and anything that differs from the dialog's look
  (`STALE`). It is forced only for what the dialog named; the branch goes only once the
  worktree is gone, and only the branch the dialog named.

### `flow_ops`

Setting up git flow writes `gitflow.*` with one `git config` per key, as one step. A finish
merges after checking HEAD is where the plan merges, and deletes after checking the branch
is merged everywhere git flow merges it. The `git flow` command line is never run. Every name
and prefix is checked in-process first, for example `The production and development
branches must be two different branches.`

### `rebase_interactive`

Git is steered with no editor window. The app writes, in the Git folder and readable by the
person only, the todo list (`pick`, `reword`, `fixup`, `drop` and full commit ids) and one
file per new message. Git runs as `git rebase --interactive` with two editor commands set
through the environment, each a fixed text, so nothing from the repository or the person is
part of a command. `commit.cleanup=verbatim` keeps the typed bytes. The module comment
explains where the folder lives and how a folder left by a killed app is found and removed.
Refusals include `The branch changed since you opened this. Open it again.` and `Commit or
stash your changes first.`

### `conflict_ops`

Continue, skip or abort an operation, and resolve conflicted files one by one. Paths are
checked with `Repo::check_relative` and reach Git only as exact paths after `--`, or under
`--literal-pathspecs` for `git rm`. Taking one side is refused when the path is not
conflicted, when either side is a submodule, when the working tree holds a folder at the
path, or when a parent folder is a symbolic link.

### `merge_tool_ops`

Runs `git mergetool --no-prompt --tool=NAME -- PATH` and nothing else. `PATH` must be, byte
for byte, a path the index lists as conflicted now. `NAME` is read from the settings by the
core; the interface sends no command, only the name its button shows, to be compared. The run
holds the write turn while the tool is open; `Stop` ends the process group.

### `background_fetch`

Auto fetch runs fetch all so that nobody notices it until it has something to say. It is not
a step. No question reaches the person: its prompts are refused (`Prompts::Refuse`), and a
fetch the GitHub sign-in answers is answered by the prompt hub alone. It starts only when no
write holds or waits for the turn, and a write that asks stops it. A remote still fetching
after `LIMIT` (5 minutes), or one that prints nothing for `SILENCE_LIMIT` (30 seconds), is
stopped and fails; a fetch that keeps printing its progress is let finish. It leaves a log
line only when a fetch changed a reference or failed, marked automatic.

### `clone_url`

The gate a pasted clone address passes before Git sees it. The module comment lists what is
accepted (`https://`, `http://`, `ssh://`, `git://`, `file://`, `user@host:path`,
`host:path`) and every refusal. A password in a URL is cut out whole before Git runs, and
Git asks for it through the credential prompt instead. See
[security.md](security.md#remote-names-and-addresses).

### `pull_ops`

The pull request panel's writes: fetching what a checkout needs (`pr/N` built from the
number only) and the step that records a merge made on GitHub, which names the number and
the base only.

### `undo_ops`

`RepoWriter::undo_run` undoes the step Cmd+Z means. It is itself a step of kind `Undo`; see
[undo.md](undo.md).

## The operation log

`crates/core/src/oplog.rs` keeps the Git commands the runner logs (all but those marked `unlogged`,
whose callers log them themselves, if at all), what they printed and how they ended, up to the limit
below. Its comment says why care is needed: the log is shown to the person and possibly pasted into
bug reports.

What an entry holds (`OpLogEntry`): `seq`, the command as a person would type it
(`display_command`), the start time and duration, the exit code (`None` when it did not run
to an exit), the output (standard output then standard error), the repository tab, the step
number, whether it is the step's main command, and for a background fetch `automatic` and
`replaces`.

- At most `MAX_ENTRIES` (500) entries are kept; older ones are dropped.
- An entry's output is capped at `MAX_OUTPUT_BYTES` (64 KiB): the first 16 KiB and the rest
  from the end, where Git puts its verdict, with `[… N bytes omitted …]` between.
- What is taken out before an entry is written: `OpLog::record` passes both the command and
  the output through `scrub` (see [security.md](security.md#redaction)). Every registered
  secret becomes `[redacted]`, then the user part, query and fragment of every word holding
  `://` are taken out. A word without `://` is left as it is.
- `OpLog::add_redaction` registers a secret: it is removed from entries already kept and
  from every later one.
- A command one of whose arguments could hold a secret the scrub does not know is logged
  with `log_command_as` (`<name>` in its place).
- A command whose new messages must reach no log line runs with `hide_subjects`: only whole
  lines of Git's message-free forms pass, and every other line becomes fixed words such as
  `(a line of Git's output that may hold a message: not shown)`.
- `OpLog::record_action` logs an action that is not a Git command and not a step (creating a
  pull request) the same way.

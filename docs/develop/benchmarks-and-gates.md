# Benchmarks and launch gates

GitPerseus's speed is held to numbers at two levels. The core's bench programs time the core's
functions on the benchmark repositories. The measurement scripts start the built app and time what
the person would see. Most of them read the fixtures that `npm run fixtures` writes (see
[fixtures.md](fixtures.md)); the `runner` and `watch` benches, `measure-launch.sh` and
`measure-memory.sh` do not.

## The core's bench programs

The bench programs are in `crates/core/benches/`. Each is declared in `crates/core/Cargo.toml`
with `harness = false`: it is a plain `main` that prints its runs and decides itself whether it
passed. `cargo bench` builds them with the release profile ("the bench profile inherits it", root
`Cargo.toml`).

Run them all with their gates:

```sh
cargo bench -p perseus-core -- --gate
```

Run one with `cargo bench -p perseus-core --bench <name>`, adding `-- --gate` to apply its gate.

Each header says what the program measures:

| Program | What it measures | Gate with `--gate` |
| --- | --- | --- |
| `status` | Status of `target/fixtures/tree` (50,000 files, 200 modified), read by `git status --porcelain=v2 -z`, by `gix`, and by the shipped `status`. The fixture is "shared and read-only: the bench fails if the index file changed." | the shipped `status`: median under 150 ms (15 runs after 2 warm-ups) |
| `graph` | The commit graph on `target/fixtures/history` (100,000 commits): first rows, complete layout, a page of rows, search, runs, and resident memory, in fresh-process samples. | see [../architecture/graph.md](../architecture/graph.md) ("The numbers it is held to") |
| `diff` | `read::diff::commit_file` on the commit tagged `fixture/diff-2000`, which changes `data/big.txt` by 2,000 lines (1,500 added, 500 removed). Report-only lines follow: an unstaged worktree diff of one file of `target/fixtures/tree`, and commit details with an added file's diff in a repository it builds. | median under 80 ms (20 runs) |
| `forecast` | `read::forecast::forecast` on `target/fixtures/history`: each call a whole forecast (the repository handle, the walk and the configuration read), median of 21 calls after 2 warm-ups, file cache warmed. | `forecast near` (a merge of the commit 50 first-parent steps below HEAD) under 5 ms; `forecast far merge` and `forecast far cherry-pick` (of the root commit, past the walk's limit) each under 50 ms |
| `undo` | What undo adds to writes, on a private copy of `target/fixtures/tree` made as `scripts/measure-stage.sh` makes one and removed at the end; each a median of 15 runs after 2 warm-ups. Two report-only lines follow: `stage lines` and `commit step record`. | `stage step record` under 10 ms; `discard copy (one modified file)` under 150 ms; `undo of a stage step (core)` under 150 ms; `record and discard of a folder (2,000 files of 2 KB)` under 1,000 ms; `undo of that folder discard (core)` under 1,500 ms |
| `auto_resolve` | `resolve::resolve` (the pure re-merge of one conflicted file, guards included) on a TypeScript file of 200 lines and one of 3,000 lines, ours adding a function at the end and theirs changing one in the middle. The first call of the process is timed on its own (`first call`: it builds the grammars' registry and the parsers); then each size is the median of 21 calls after 2 warm-ups, the parse cache emptied before each call. It needs no fixture. | the 200-line median under 20 ms and the 3,000-line median under 150 ms |
| `refs` | The references read (`read::refs::list`), median of 15 reads after 2 warm-ups, on `target/fixtures/history` and on a repository it makes with a line of 2,000 commits and 1,000 branches, each with an upstream. | none yet |
| `runner` | What `GitRunner::run` adds to one Git process: `git --version` through the runner against a bare `Command::output()`, 301 of each after 20 warm-ups, in turn. | none yet |
| `watch` | A burst of 10,000 file events through the watcher's reporting loop (`watch::feed`), three kinds of burst, each a median of 7 runs after 1 warm-up. | none yet |

The three programs with no gate accept `--gate` and exit 0: "Accepted so `cargo bench -- --gate`
runs this bench too; no threshold is decided."

### What a gate compares against

A gate compares the measured number with a fixed limit written as a constant at the top of the
bench program: `GATE` in `status.rs` and `diff.rs`, `NEAR_MS` and `FAR_MS` in `forecast.rs`,
`STAGE_RECORD_GATE`, `DISCARD_COPY_GATE`, `UNDO_STAGE_GATE`, `FOLDER_DISCARD_GATE` and
`FOLDER_UNDO_GATE` in `undo.rs`, `SMALL_MS` and `LARGE_MS` in `auto_resolve.rs`, and `FIRST_ROWS_MS`, `COMPLETE_MS`, `PAGE_MS`, `SEARCH_MS`,
`RUN_MS` and `RESIDENT_LIMIT` in `graph.rs`. A failed gate exits non-zero.

No bench stores a baseline from an earlier run, and none compares with one. To hold the code to a
new number, change the constant in the bench program and say why in the commit.

### What a bench needs

- The fixtures: every program that reads `target/fixtures/history` or `target/fixtures/tree`
  panics with "run `npm run fixtures`" when it cannot open them.
- `graph` makes a second repository once at `target/fixtures-upstreams`, which borrows the
  fixture's objects and adds branches with upstreams. It records which fixture it was made from
  and is made again when that differs.
- `diff`, `refs`, `runner`, `undo` and `watch` give the Git they start no global or system
  configuration (`GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`) and a `HOME` of its own
  (in `diff`, the `HOME` comes from the one caller of its `git` helper).

**The benches are not isolated as the tests are.** No bench builds Git's environment from nothing.
The benches' own plain `git` calls (in `diff`, `refs`, `watch`, `undo`, `runner`, `graph` and
`forecast`) inherit your shell's whole environment, with the variables above added where a bench
sets them. `runner.rs` and `undo.rs` start from `std::env::vars()`, and `status` runs the shipped
status with `EnvSource::fixed(std::env::vars().collect())`. Git started through the core's runner
gets the environment the runner builds for it
([../architecture/security.md](../architecture/security.md), "No prompt or editor opens, and the
environment cannot redirect Git"); the status read's `git status` removes less, and keeps an
inherited `GIT_TRACE*`
([../reference/git-config.md](../reference/git-config.md#git-processes-started-outside-the-runner)).
`status`, `graph`, `forecast` and the `watch_memory` example open the fixture with `Repo::open`,
which reads your global Git configuration. `graph` and `forecast` also run plain `git` with no
isolation at all (`forecast`'s `git` helper, `graph`'s `priority_branches` and the `rev-parse` in
`make_upstream_fixture`). Run the benches from a shell with no Git variables set, and know that your
`~/.gitconfig` is read.

### The memory example

`crates/core/examples/watch_memory.rs` prints the resident memory of watching
`target/fixtures/tree`, before and after `watch::watch`. It has no gate. Run it with:

```sh
cargo run --release -p perseus-core --example watch_memory
```

## The launch gates

The scripts in `scripts/` start the release app in measurement mode and judge what it reports.

### What every script needs

- A built app. Each script runs `target/release/perseus`, or the binary `PERSEUS_BIN` names, and
  stops with "run npm run tauri build first" when it is not there.
- An unlocked screen: the scripts start the release app, and its windows appear briefly. Of the
  scripts' own headers, only `measure-launch.sh` says "Windows appear briefly"; the other three
  say neither. The marks are sent only once a frame has been presented.
- `node` on `PATH`: each script judges the app's output file with an inline Node.js program.
- `measure-scroll.sh` and `measure-stage.sh` also need the fixtures ("run npm run fixtures
  first").

Each script stops every process it started, by process ID, on exit, on failure and on Ctrl-C:
`measure-launch.sh`, `measure-scroll.sh` and `measure-stage.sh` through `scripts/lib/proc.sh`,
`measure-memory.sh` through its own `stop_started` (it uses `proc.sh` only for `descendants`).
`measure-launch.sh`, `measure-scroll.sh` and `measure-stage.sh` give each run a watchdog of 45 s
(`WATCHDOG_S`) in case the app cannot end the run itself. `measure-memory.sh` has none: it waits
30 s (`WAIT_S`) and then stops the app itself.

### The scripts

| Script | What it measures | Limit |
| --- | --- | --- |
| `scripts/measure-launch.sh` | Runs the app 5 times with `--measure` and reads `launch_ms` (process creation to the first presented frame) from each run. Prints every run, the first (coldest) and the median. | median under 1,000 ms; any failed run fails |
| `scripts/measure-memory.sh [<repo>]` | Starts the app with `--measure <file> --stay-open` (and `--repo <repo>` when given), waits 30 s, then sums resident memory over the app, its child processes, and every `com.apple.WebKit.*` process that appeared after launch (on macOS those are not children of the app). 1 MB is 1,000,000 bytes. With a repository, the run fails if no graph rows were drawn. | under 250 MB |
| `scripts/measure-scroll.sh` | `--measure <file> --repo target/fixtures/history --scroll --commits 100000`: when the first graph rows are drawn, then a scripted scroll through the whole graph, then twice a click on the 2,000-line file of the commit tagged `fixture/diff-2000` until the diff editor is painted. | `first_graph_ms` under 1,000; at least 95% of the run's 60 fps frame slots on time; no blank row; `diff_ms` (the first, which loads the editor's code) under 150; `diff_warm_ms` reported only |
| `scripts/measure-stage.sh` | Copies `target/fixtures/tree` into a fresh folder under `target/`, refreshes the copy's index, and runs `--measure <file> --repo <copy> --stage`: a click on Stage of the first unstaged file until the staged list showing it is painted. The copy is deleted afterwards. | `stage_ms` under 100 |

`measure-memory.sh` refuses to start while another app is starting WebKit processes, since those
would be counted: "another app is starting WebKit processes (Safari?); quit it and retry".

`measure-scroll.sh` raises the graph's commit limit "for this run only (never saved) so the graph
holds the whole 100,000-commit fixture". It counts frame slots, not frames: `frames` is the 60 fps
slots the run lasted and `over_budget` the slots missed, "so a 300 ms stall counts as 17 missed
slots".

`measure-stage.sh` never writes the shared fixture: "The shared fixture is never written." It
makes the copy with `cp -cR` (a copy-on-write clone) where the volume can, else `cp -R`. Its index
refresh (`git -C "$copy" update-index -q --refresh`) runs with your shell's environment: a
`GIT_INDEX_FILE` or `GIT_DIR` set there would make it write another index, not the copy's, and it
reads your `~/.gitconfig`.

`measure-memory.sh`, `measure-scroll.sh` and `measure-stage.sh` take `--self-test`, with no app:
for `measure-scroll.sh` and `measure-stage.sh` it checks their pass and fail rules on sample files;
for `measure-memory.sh` it checks its counting (the sum, the helper names, the walk of a process
tree), not the 250 MB rule. `scripts/measure-scripts.test.ts` runs those
self-tests in `npm test`.

## Measurement mode

The app has a measurement mode for these scripts (`src-tauri/src/measure.rs`):

```text
perseus --measure <out.json> [--repo <path>] [--scroll] [--stage] [--commits <n>] [--stay-open]
```

- Without `--measure <file>`, every other flag is ignored and the app starts normally. A bare
  `--measure` with no file is an error, and so is `--commits` without a whole number from 100 to
  100,000; the app then exits with code 2 before any window exists (`run` in
  `src-tauri/src/lib.rs`).
- Measurement mode never reads or writes the person's settings (`AppState::without_settings`).
  `--commits` sets the graph's commit limit for this run only. The background fetch timer is off.
- `--stage` changes the repository's index: "give it a copy".
- The app writes `<out.json>` after each mark, atomically, and exits by itself: 0 when every
  expected mark arrived, 1 on an error or after `TIMEOUT` (30 s from process creation) without
  them. The timeout's error names the marks that are missing.
- `--stay-open` keeps the app running after the file is written and turns the timeout off, so
  `measure-memory.sh` can sample it; that script stops the app itself.

The output file always holds the keys `launch_ms`, `first_graph_ms`, `scroll` (with `frames`,
`over_budget`, `blank_rows`, `p95_ms`), `diff_ms`, `diff_warm_ms` and `stage_ms`, each `null` until
recorded, and `error` on failure.

### The marks

The interface sends marks with the command `measure_mark`. Outside measurement mode the command
does nothing. `measure_config` tells the interface whether to run the scroll or stage script.

| Mark | Sent by | Records |
| --- | --- | --- |
| `FirstFrame` | `markFirstFrame`, called in `src/Root.tsx` | `launch_ms` |
| `FirstGraphRows` | `markFirstGraphRows`, from `src/features/graph/GraphCanvas.tsx` on the first frame that draws rows with their data | `first_graph_ms` |
| `ScrollDone` | `runScrollScript`, started by `scrollIfMeasuring` once the graph is complete | `scroll` |
| `DiffShown` | `runDiffScript`, started from `src/features/layout/Workspace.tsx` after the scroll run; sent twice | `diff_ms`, then `diff_warm_ms` |
| `StageShown` | `runStageScript`, started by `stageIfMeasuring` from `src/features/changes/ChangesPanel.tsx` | `stage_ms` |

How the interface times them (`src/measure/measure.ts`):

- A mark is sent only after the frame has been presented: the second of two nested
  `requestAnimationFrame` callbacks (`afterNextPaint`).
- The scroll run moves the graph from top to bottom in `SCROLL_DURATION_MS` (20,000 ms), by time
  rather than a fixed step, and records the interval between each pair of frames. `scrollStats`
  rounds each interval to 60 fps slots of `FRAME_SLOT_MS` (1000/60 ms). Blank rows come from the
  graph's running total `data-blank-rows-total`, read before and after the run; a missing
  attribute fails the run instead of reporting zero.
- The diff run selects the commit tagged `fixture/diff-2000`, clicks `data/big.txt`, and times the
  click until the diff editor is presented; it closes the diff and does it again.
- The stage run waits for the login shell lookup to end (`shell_env_fallback`), then clicks the
  Stage button of the first unstaged file that is not a folder and times it until the staged list
  showing that file is presented.

## The headline numbers, one run

Being quick is the app's promise, and the repository holds it to numbers. The bench programs in
`crates/core/benches/` time the core, and the scripts in `scripts/` start the release app and time
what a person would see. A gate fails when its number reaches its limit, or for the scroll when
fewer than 95% of the frame slots are on time. `npm run check` runs the bundle gate; the benches
and the scripts are run by hand (there is no CI). The fixtures they read are generated
repositories: a history of 100,000 commits and a tree of 50,000 files.

| What is measured | Limit | One run |
| --- | --- | --- |
| Launch to the first frame shown, median of 5 runs | under 1,000 ms | 327 ms |
| Idle memory after 30 s, the app and its web view processes | under 250 MB | 198 MB (4 processes) |
| Scrolling the whole 100,000-commit graph, in 60 fps frame slots | 95% on time, no blank row | 1,200 slots, 0 missed, 0 blank rows |
| A file staged in the 50,000-file tree, until it shows as staged | under 100 ms | 64 ms |
| The first 2,000 graph rows of 100,000 commits, median of 5 | under 150 ms | 55 ms |
| Status of the 50,000-file tree with 200 files changed, median of 15 | under 150 ms | 111 ms (`git status`: 239 ms) |
| The interface code loaded at launch | under 1,500,000 bytes | 569,611 bytes |

The last column is one run on one machine (an Apple silicon Mac, release build,
25 December 2026). Your numbers will differ; the limits are what the repository holds itself to.
Other gates cover a 2,000-line diff, the merge preview, the cost of undo and automatic
resolution: see the sections above.

How it stays quick: nothing runs at launch that can wait; reads of a repository run in-process
with gitoxide; the graph draws only the rows in view and works out text, dates and counts once;
bursts of file events and typing are coalesced before anything is read
([the whole app on one page](../architecture/index.md)).

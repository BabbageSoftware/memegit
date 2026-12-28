# The commit graph

The commit graph goes from Git to pixels in four stages:

1. A walk thread in the core reads commits and lays them out into compact rows
   (`crates/core/src/graph/`).
2. The command layer holds one graph per tab, replaces it when the references change, and answers
   row, length, position, run and search questions (`src-tauri/src/state.rs`,
   `src-tauri/src/commands/read.rs`).
3. The interface keeps a small window of row pages (`src/features/graph/rowCache.ts`).
4. One canvas the size of the viewport draws the rows in view (`src/features/graph/GraphCanvas.tsx`,
   `src/features/graph/draw.ts`).

The speed promise rests on this page more than on any other. The numbers it is held to are at the
end.

## What the graph holds

`GraphStore` (`crates/core/src/graph/store.rs`) holds the newest commits reachable from HEAD, the
branches and the tags, at most a limit given when it starts. Rows are newest first, children above
their parents, each commit on a lane with the lines that join it to its parents.

`GraphOptions` (`crates/core/src/graph/mod.rs`) says what to read:

- `limit`: the most commits the store holds. It comes from the settings' `graph_commit_limit`
  (`DEFAULT_GRAPH_COMMIT_LIMIT` = 1,000, allowed range `GRAPH_COMMIT_LIMITS` = 100 to 100,000, in
  `src-tauri/src/settings.rs`).
- `scope`: a `GraphScope`.
  - `All`: HEAD and every branch, remote branch and tag.
  - `CurrentBranch`: HEAD and the upstream of the checked-out branch, when it has one that exists.
    Only where the walk starts changes; labels are still read from every reference.
  - `Mine`: what `All` walks, but only commits whose author e-mail is `email` (both trimmed, case
    ignored) get rows. The others still count toward the limit. With no e-mail nobody's commits
    are shown.
- `email`: the person's e-mail, from `Repo::user_email`, read fresh each time a graph starts.
- `priority`: the priority list, most significant first: branch names and patterns (entries with
  `*` or `?`). The walk turns it into branches with `priority_glob::expand` (below). A name that is
  no local branch, or a repeat, is ignored, and so is every branch past the 16th (`MOST` in
  `priority_glob.rs`).

The walk stops after `limit` commits. No commit is read unless it gets a row, is a parent of one
(its line needs it), or a reference points at it; priority lines read a little more (below). In
`Mine` the walk also reads the commits that get no row: they count toward the limit.

`GraphLen` reports progress: `known` (rows `0..known` are final), `complete` (the walk has ended)
and `truncated` (the walk stopped at its limit with history left). A history of exactly `limit`
commits is not truncated: the walk ran out of commits, not room.

## The two walks

`GraphStore::start` runs the streaming walk. It goes newest first by committer time and publishes
rows as it goes. A commit's time is lowered to its child's when the child is older (clock skew), so
a parent is never taken before a child that led to it. Commits with the same time are taken
together and placed children first. Each commit is read once, when first reached; its parents,
author, time and message are kept until it is placed.

Clock skew can still place a parent before a child reached by another path. The streaming walk
notices when it later takes that child. It ends at once, keeps the rows placed before, and
completes with `needs_exact()` true.

`GraphStore::start_exact` takes the same commits in the same order, but places none until it has
all of them. It then places them in topological order, like `git log --date-order`, working only on
node numbers. No rows are known until it is complete.

The command layer decides which to run (`GraphSlot::exact` in `state.rs`): once a graph of a tab
needed the exact walk, every later graph of that tab is exact.

Both walks run on a thread named `memegit-graph`. `start` and `start_exact` return at once. Each
walk opens its own `gix` handle (`Repo::gix_for_read`), so the pack and index pages it maps leave
resident memory when it ends. A panic in the walk becomes the error "Reading the history stopped
unexpectedly." with the rows before it kept. Dropping the store sets its stop flag and unparks the
walk thread.

## Publishing and progress

The walk keeps placed rows to itself until a batch is ready, then publishes them under the store's
write lock. While the walk goes on, it checks only when a same-time group ends (the next commit
taken has another committer time), and publishes when either holds:

- the rows not yet shared reach `FIRST_PUBLISH_ROWS` = 128 for the first batch (the first
  screenful), `PUBLISH_ROWS` = 1,024 for later ones;
- `PUBLISH_EVERY` = 20 ms has passed since the last publish.

`PUBLISH_EVERY` is therefore not a bound on the time between publishes: a long same-time group
(many commits with one committer time) is placed whole before the next check. While the walk goes
on, the last row placed is held back from `known`: its lines depend on the row after it
(`Walk::publish`, `share_rows` in `store.rs`).

Progress goes to the `on_progress` callback at most once every `REPORT_EVERY` = 100 ms. A report
held back by that pacing is delivered by a timer thread (`memegit-graph-report`, started at the
first report held back) once the interval has passed, so a quiet stretch never leaves a stale
count. The last report has `complete: true`; the final report waits out the rest of the interval
rather than skipping it. Nothing is reported once the store is dropped.

When the walk completes, the store sorts row numbers by id (`by_oid`) for binary search and shrinks
its buffers.

## What a row costs

Per placed commit the store keeps its 20-byte id, author time, author (an index into a table of
distinct people), message (in one shared buffer) and the lane decisions in `Log`: about 100 bytes
plus the message (module comment of `store.rs`). `GraphRow` values are built only for the rows
asked for.

`Column` and `Packed` (`layout.rs`) hold the per-row data in fixed blocks of `BLOCK` = 4,096
entries, so growing never copies or over-allocates by more than one block.

## Layout

`Lanes::place` (`layout.rs`) places one commit at a time. Each lane is free or carries a line down
to the commit it waits for:

- A commit takes the leftmost lane waiting for it (other lanes waiting for it end there), or the
  leftmost free lane.
- Its first parent continues in its lane, unless a lane already waits for that parent.
- Every other parent joins the lane waiting for it, or starts a new line in the leftmost free lane
  with a new colour.
- Lanes are reused as soon as a line ends, so the lane count follows the number of branches alive
  at once.

Lane numbers are 16-bit. Two cases end the walk with an error (`TooManyLanes`): more than 65,534
lines alive at once, and a commit with 32,768 or more parents (the parent count shares its 16-bit
word with the merge flag, `MERGE` = `0x8000`).

`Log` keeps only what each placement decided (a few 16-bit words per commit), plus the lane colours
every `CHECKPOINT` = 256 rows. `Log::layout` replays from the nearest checkpoint to rebuild the
edges of any range of rows. That is how `GraphStore::rows` builds edges for a page without keeping
them.

Colours are numbers. The interface picks the palette (`--mg-lane-0` to `--mg-lane-7` in
`src/styles/theme.css`, taken modulo the list).

## Priority branches

`Lanes::reserve` keeps the leftmost lanes for priority lines, lane `i` for line `i`
(`priority.rs`, `layout.rs`). Each priority branch that exists has a line: the commits reached from
its start by first parents. The start is the branch's tip, or its upstream's tip when the upstream
is ahead and the branch has nothing of its own. That is told by reading at most
`UPSTREAM_READS` = 1,000 commits (and never more than `limit`) before the first row; past that, the
tip. A commit on several lines belongs to the first.

`Lines` learns which commit is on which line while the walk goes, with no pass of its own over
history. A start the walk does not begin from (in `CurrentBranch`, a branch the checked-out one only
passes) gets a cursor that follows first parents just ahead of the walk, at most `limit` steps. The
exact walk moves every cursor to its end before it places a row. With no priority branch nothing
here does any work.

The list is saved per repository in the settings (`priority_branches`, keyed by the canonical
common git directory, so every worktree of a repository shares it; at most
`MAX_PRIORITY_BRANCHES` = 16 entries).

An entry is a branch name or a pattern: an entry with `*` or `?`, which no branch name can hold.
`*` matches any run of characters, `/` and the empty run included; `?` matches one Unicode scalar
value. Nothing else is special, and a pattern is matched against the whole short name of a local
branch, case and all. `priority_glob.rs` holds the matcher and the expansion. Its interface twin is
`src/features/priority/priority.ts` (`matches`, `expand`), which orders the left panel; both are
held to one table, `crates/core/tests/data/priority-glob.json`. The matcher is iterative and goes
back only to the last `*`; no regular expression is built. Its worst case is about the pattern's
length times the name's: a pattern of a long literal after `*`, against many long names that
nearly match it. Only the person can make both, and patterns are held to 255 bytes and 8
wildcards.

`expand` goes through the entries in order. A name stands for its branch when it exists. A pattern
stands for every local branch it matches that no name on the list names and no earlier pattern
took, in the Local list's order: byte order of the name, the order the reference store yields
references in (`Tips::read` sorts them by full name; `read::refs::list` gets the local branches
from gix in the same order). The result is cut after 16 branches, and then lines are made from it
as from a list of names. `Walk::tips` (`store.rs`) expands once per graph build, and only when the list
holds a pattern; a list of names only is handed to `Lines::new` as it is, so it does exactly what it
did before patterns. Expanding 5,000 local branches by 16 patterns takes about 1.4 ms in a release
build (11 ms in a debug one) (`priority_glob::tests::expanding_five_thousand_branches_by_sixteen_patterns_is_quick`).

## Runs

A run is several commits along one line, each the first parent of the one above, from an anchor
toward a target (`crates/core/src/graph/run.rs`, `run`).

The store keeps no parent ids, so `run` reads first parents from the repository. Every read is
bounded by the rows between the run's two ends: a child is always above its parents, so a line
between two rows passes only through the rows between them. Those rows are read from the store
once per call, and each of their commits is read from the repository at most once.

- `MAX_RUN` = 200: the most commits a run holds; `capped` says the run stopped there.
- `REACH` = 5,000: a target farther than this many rows from the anchor counts as the row at that
  distance (this does not set `capped`).

`RunTo` says where to go: `Row(oid)`, `Newer(oid)` (one commit above, on its line) or
`Older(oid)` (its first parent).

## Search

`GraphStore::search_capped` (`store.rs`, `search.rs`) finds rows whose full message, author name or
author e-mail contains the query (case ignored), or whose id starts with the query when it is at
least four hexadecimal digits. An empty query matches nothing.

- It searches the rows known when it starts, `SLICE` = 4,096 rows per hold of the read lock, so the
  walk goes on publishing between slices.
- Whether each person matches is decided once per person, not per row.
- The `graph_search` command caps an answer at `MAX_MATCHES` = 10,000 matches
  (`matches_within` in `commands/read.rs`); `capped` and `searched` say where it stopped.

## The command layer's graphs

`AppState` holds one `Graph` per open tab in `graphs` (`state.rs`). A `Graph` is the store plus its
`generation`, whether it is `exact`, the `limit`, `scope` and `email` it was started with.

`generation` counts from 0 and goes up by one each time the tab's graph is replaced. It is never
reused. Every answer about rows carries it, so the interface can drop pages of a replaced graph.

When a graph is replaced:

- **Reference change.** `AppState::refs_changed`, called for every `Refs` scope from
  `events::repo_changed`. If a replacement started for an earlier change is still walking, one more
  is queued for when it completes. A burst of changes therefore starts at most two graphs.
- **Exact walk needed.** `AppState::graph_completed`: a streaming graph that completed with
  `needs_exact()` is replaced once with an exact one.
- **Scope change.** `AppState::set_graph_scope` (command `graph_set_scope`). It starts a new graph
  when the scope differs from the one last asked for, or when `user.email` moved. Mine without an
  e-mail changes nothing.
- **Limit change.** `AppState::set_graph_commit_limit` replaces every open tab's graph. The same
  limit again replaces nothing.
- **Priority change.** `priority_branches_set` (`commands/priority.rs`) sends a `Refs` change
  through `events::repo_changed` for every open tab of the repository, so each graph is rebuilt
  with the list. A branch renamed in the app keeps its place (`follow_rename`).

A tab's first graph (generation 0) always starts in `All`; its scope is set only once it has one
(`sync_graphs`). A reference change that arrives while the first graph starts is kept and applied
once it is in place.

`start_replacement` starts the next store with the `graphs` lock released, then puts it in place
under the lock, unless a later replacement was decided meanwhile or the tab closed or went away.
Replaced graphs are dropped after the lock is released: dropping one frees its rows.

Every graph's progress goes through `graph_progress` in `src-tauri/src/lib.rs`. It sends the
`GraphProgress` event (at most 10 a second per graph, from the walk's pacing) and hands the
report to `AppState::graph_progressed`, which logs why a walk ended early and replaces graphs as
above.

## What the interface asks, and the checks on it

All of these commands take the tab's id. Each looks the repository up (refused with the
missing-folder error when the tab is gone), clones the `Arc<Graph>` and reads the store after every
lock is released (`live_graph`). `graph_rows`, `graph_index_of`, `graph_run` and `graph_search` read
on a blocking thread (`off_thread`). `graph_len` reads only the store's length and answers on the
async runtime. `graph_set_scope` runs on a blocking thread through `off_main`.

| Command | Answer | Checks and caps |
| --- | --- | --- |
| `graph_len` | `GraphLength`: generation, known, complete, truncated, scope, limit, email | none |
| `graph_rows(start, end)` | `GraphPage`: generation, rows, `capped` | clamped to the rows known; at most `MAX_PAGE_ROWS` = 1,000 rows (laying out holds the read lock and costs more with more lines alive) |
| `graph_index_of(oid)` | `GraphIndex`: generation, index, `past_limit`, `outside_scope`, `needs_exact` | expects a full 40-character id; any other text is not refused, it is simply not found |
| `graph_run(anchor, to)` | `GraphRun`: generation, commits, capped, complete | full ids; `complete` is read before the run, so a walk ending meanwhile reads as not complete |
| `graph_search(query)` | `GraphMatches`: generation, complete, truncated, searched, rows, capped, scope, limit | at most `MAX_MATCHES` matches; `complete` read before searching |
| `graph_set_scope(scope)` | `GraphLength` of the graph now in place | runs off the async runtime's threads, through `off_main` (it may open the repository to read `user.email`) |

`past_limit` is true for a commit the walk reached and did not load because it stopped at its
limit. `outside_scope` is true for a commit that has no row because of the scope (see
`GraphStore::outside_scope`). Both are meaningful only once the walk is complete.

## The interface side

### The canvas and virtual rows

`GraphCanvas` renders a scroll element whose content is an empty block as tall as the history
(`ROW_HEIGHT` = 28 px per row), with one canvas the size of the viewport drawn over it. Rows are
identified by index while scrolling and by commit id for selection.

Everything that changes per frame lives in the `GraphView` class, outside React. `schedule()` asks
for one animation frame at a time. A frame is drawn when the scroll position, the rows, the theme,
the pixel ratio (watched with `matchMedia`, nothing per frame) or the size (a `ResizeObserver`)
change. `setShownRows` sets the spacer's height directly, not through React, so the height, the
scroll position and the rows drawn change in the same frame.

The graph column grows with the lanes seen and only grows. Its width is told to the owner
(`onGraphWidth`) when it changes, never per frame; the workspace writes it as `--mg-graph-col` on
the History section with no render.

### Following the core's graph

`GraphView.apply` takes news of the graph's length, from `graph_len` or a `GraphProgress` event
(`onGraphProgress` in `src/ipc/events.ts`). Answers and events arrive in any order:

- An older generation is ignored.
- Within a generation the view never goes back to fewer rows, nor from complete to walking.
- A newer generation replaces the one shown. The scroll height keeps the old row count (`held`)
  until the new graph covers the view or is complete, so a graph still being laid out never
  shortens the view.

After a scope change the view goes to the selected commit once found, else to the top. Until the
new graph's rows there have arrived, the old rows stay drawn: never a blank view.

The workspace does nothing for the graph on a `Refs` change: "the core replaces it and its progress
events carry the new generation" (`Workspace.tsx`).

### The row cache

`createRowCache` (`rowCache.ts`) fetches rows a page at a time with `graph_rows` and serves them
from memory:

| Constant | Value | Meaning |
| --- | --- | --- |
| `PAGE_SIZE` | 200 | rows per request |
| `LOOK_AHEAD_PAGES` | 1 | pages fetched beyond each end of the range asked for |
| `MAX_PAGES` | 6 | pages kept; about 1,200 rows (a page of the 100,000-commit fixture is about 234 KB as JSON) |
| `MAX_IN_FLIGHT` | 4 | requests on their way at once; visible pages are asked for first |
| `MAX_LEFT` | 2 | requests for pages the view has left that may give up their slot to a page in view |
| `RETRY_MS` | 1,000 ms | a failed page is not asked for again for this long |
| `REQUEST_TIMEOUT_MS` | 5,000 ms | a request with no answer gives its slot back; a late answer is still taken |

An index means something only within one generation. Every reply says which generation answered. A
reply from an older generation is never stored; when it answers a request sent since the cache last
moved or was invalidated, its page is asked for again at once while it is still wanted (once until
the cache next moves or is invalidated), and when that reply is dropped too, the page rests for
`RETRY_MS`. A newer one moves the cache to it and calls
`onNewerGeneration` (the view then reads `graph_len`). When the cache moves, the pages of the
generation on screen are kept aside, so the view can keep drawing them until the new generation's
rows for the same range arrive. The two are never mixed in one frame (`RowCache.view`). Past
`MAX_PAGES`, the least recently used page not in the current plan is dropped. A page that arrived
short while the core was still walking is fetched again once more rows are known (`setKnown`).

### Other questions the view asks

- `locate()` asks `graph_index_of` for the selected commit or the commit to reveal. One question at
  a time; progress events ask again while the walk has not reached it. A commit the scope left out
  changes the scope to All once and is shown there, with the notice
  "Showing all commits to show this one." A commit past the limit gets
  "That commit is older than the newest N commits loaded. Raise the limit in Settings to show it."
  (`limitText.ts`).
- `fetchRow` asks for one row (`graph_rows(i, i + 1)`) whose page is not in memory: for a row an
  arrow key or a search match moves to, for the selected commit whose menu is opened from the
  keyboard (⇧F10 or the menu key, `menuForSelection`), and for the selected commit once located.
  The answer is taken only when it is of the graph in place when asked, that graph is still in
  place, and the caller still wants the row (for example, the selection has not changed).
- `RunAsks` (`runAsks.ts`) asks `graph_run`: one ask on its way at a time, at most one waiting,
  which a newer ask replaces. An answer from another graph than the one in place is not taken. When
  it answers the newest ask, that ask goes again in the view's graph; when the answer came from a
  newer graph, nothing is asked until the view has that graph. Such an answer to an older ask is
  dropped. In the graph in place, an older ask's answer that is a run is still painted as
  progress, but never replaces what the newest ask's answer gave. The run's ids are made into a set
  once (`runSet`), which each frame tests its rows against.
- `SearchBox` (`SearchBox.tsx`) sends `graph_search` `SEARCH_PAUSE_MS` = 150 ms after typing stops.
  Only the newest query's answer is used. When the graph is replaced the matches are dropped and
  the search runs again; an answer given while the walk ran is asked again once it completes. The
  palette's Commits section (`palette/commitSearch.ts`) follows the same rules, for queries of
  three characters or more.

A press, a click, the hover card and the arrow keys act on the rows the last frame drew
(`drawnRow`, `drawnCount`, `drawnStale`), never on rows the screen does not show.

### Drawing and its caches

`drawGraph` (`draw.ts`) draws the visible rows in columns: the branch column (labels), the graph
column (lanes, a band per row, dots), a bar in the lane's colour, then summary, author and date.
Every colour comes from the theme's CSS variables. Every piece of repository text is drawn with
`fillText` and cut to fit by measuring, never by markup.

What a frame does not redo:

- `TextFitter` remembers measured widths and fitted texts, keyed by whole width then text, so no
  key string is built per row per frame. Each map is cleared past 4,000 entries, and when the font
  or the theme changes. Text longer than `TEXT_CAP` = 400 characters is cut before it is measured.
  A cut never falls inside a character (`graphemeCut`).
- Relative dates use strings built once (`0s`…`59s`, `0m`…`59m`, `0h`…`23h`, `0d`…`27d`); dates of
  rows older than four weeks are kept in a map, cleared past 1,000 entries.
- The `+N` counts `+0`…`+99` are built once (`COUNTS`).
- The current branch's pill text is built when the branch changes; the run's set when the run
  changes.
- Remote marks (`remoteMarks.ts`): what each pill carries about remotes is worked out once per
  references read (`pillMarks`), never while drawing. Each mark is prepared once as a `Path2D`. A
  read that moved no mark (`sameMarks`, most fetches) schedules no frame. At most `MOST` = 3 marks
  per pill, then `+N`.
- Pill layout (`placeLabels` in `draw.ts`) is the one place a pill's width is worked out: the
  draw loop, the hit test (`pillAt`, `labelAt`), the hidden count, the hover card's spans and a
  drag target's ring all use it. A pill is its text, 8 px of padding, and room for its icons:
  `LOCAL_ROOM` (a mark and a gap) before a local branch's name for the local mark,
  `REMOTE_ROOM` before a remote branch's name for its server's icon, a worktree's folder, and
  after a local branch's name its servers' marks. A pill cut to fit cuts its name, never the
  icon it starts with; a first pill shows the number of its servers' marks (all down to none)
  that shows the most characters of its name, the most marks among equals (a mark given up adds
  the pill's `+k`, so fewer marks do not always leave more room).
- Two candidate layouts (`layoutRow`, `chooseLayout`): A with the local marks, B without them
  (every local pill of the row at once). B is laid out only when A is not perfect (it hides a
  label, or its first pill is a branch's cut name). The row uses the `better` one: (a) readable,
  a cut branch name showing at least `MIN_NAME` = 3 code points or all of a shorter name; (b)
  fewer labels hidden; (c) more of the cut name's first `MIN_NAME` characters; a tie keeps A.
  Against B the row never hides more labels and never shows fewer characters on a pill, except
  that a name may be cut down to no fewer than 3 characters to keep its mark. An empty name can
  still be drawn where B has none either (the narrowest columns). Both candidates are written
  into buffers kept for the module's life; every consumer reads the chosen one, so nothing is
  allocated once their lists have grown. `localMark.property.test.ts` checks this over seeded
  random rows at widths from 80 to 360.
- The local mark (`drawLocalMark`) strokes `LOCAL_GLYPH` (`icons/hostPaths.ts`), the path the
  panel's `LocalIcon` draws, prepared once as a `Path2D`: one cached stroke per local pill.
- A ghost (what an action about to be chosen would do) adds dashed marks. With no ghost a frame
  does one null check and one integer compare per row in view, and allocates no marks.

`src/features/graph/remoteMarks.perf.test.ts` holds that, after the first frame, a frame makes no
`Path2D`, and that 1,000 rows of labels in view allocate no map, set or array and work out no
marks.

### Hover

Hovering a row's part of the branch column for `HOVER_MS` = 120 ms, when that row hides something
there (a name cut, a `+N`), shows a card with every label in full (`hoverCard.tsx`). It is the
graph's one listener for pointer movement with no button down. It does arithmetic on a box read on
resize and scroll, and touches state only when the row or the side of the column under the pointer
changes. A scroll, a key, a press elsewhere, a drag and new rows hide it.

## The numbers it is held to

Core, `cargo bench -p memegit-core --bench graph -- --gate`, on the 100,000-commit fixture
(`target/fixtures/history`, made by `npm run fixtures`), each store started with the fixture's size
as its limit (`crates/core/benches/graph.rs`):

| Gate | Constant | Limit |
| --- | --- | --- |
| first 2,000 rows known after `start` (median of 5 fresh-process samples) | `FIRST_ROWS_MS` | < 150 ms |
| layout complete after `start` (median of 5) | `COMPLETE_MS` | < 1,500 ms |
| `rows(50_000, 50_200)` (slowest of 10 calls) | `PAGE_MS` | < 2 ms |
| `search("needle")` (slowest of 3 calls) | `SEARCH_MS` | < 300 ms |
| `run` from row 50,000 to 52,000 and back (slowest of 10 calls) | `RUN_MS` | < 20 ms |
| resident memory a completed store adds, `start` and `start_exact` | `RESIDENT_LIMIT` | < 25 MB |

The narrower scopes (`Mine`, `CurrentBranch`), two priority branches, and three upstream samples
("Upstream ahead", "Upstream far", "Cursor catch-up", on a second repository the bench makes at
`target/fixtures-upstreams`) are held to the same gates. The operating system's file cache is warmed
before sampling.

App, `scripts/measure-scroll.sh`, the release app with
`--measure <file> --repo target/fixtures/history --scroll --commits 100000`:

- `first_graph_ms` (process start to the first graph rows drawn) under 1,000 ms;
- at least 95% of the scroll run's 60 fps frame slots on time;
- no blank row (a row drawn without its data, counted in `data-blank-rows-total`).

`scripts/measure-launch.sh` holds the launch (process creation to the first presented frame) to a
median under 1,000 ms over 5 runs; `scripts/measure-memory.sh` holds idle memory under 250 MB.
How to run them is in [../develop/index.md](../develop/index.md).

## Rules a change must keep

- The graph never reads all of history. The walk reads at most `limit` commits, plus their
  parents, the commits references point at, and the bounded priority reads.
- A row is final once known: rows `0..known` never change for a store. Anything that would change
  them is a new graph, with a new generation.
- An index is meaningful only with its generation. Every answer about rows carries the generation;
  the interface never mixes rows of two generations in one frame.
- No store starts while the `graphs` lock is held. No repository is read while an `AppState` lock
  is held, with one exception outside the graph: `sync_watchers` opens each new watcher's
  repository while holding `watchers` (see [state-and-events.md](state-and-events.md)).
- Nothing per frame allocates what a references read, a theme change or a run change could compute
  once. Nothing new runs per pointer move.

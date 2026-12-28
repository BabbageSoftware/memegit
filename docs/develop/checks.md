# Checks and tests

## `npm run check`

`npm run check` runs `scripts/check.sh`. The script is the project's full check. It puts
`node_modules/.bin` first on `PATH` and runs from the repository root.

### The two halves

The steps fall into two halves that share no inputs, and the two halves run at the same time:

| Half | Steps, in order |
| --- | --- |
| web | `tsc --noEmit`, `node scripts/check-comments.mjs`, `vitest run`, `vite build`, `scripts/check-bundle.sh` |
| rust | `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `node scripts/third-party-notices.mjs --check`, `cargo test --workspace` |

What each step proves:

- `tsc --noEmit`: the TypeScript of `src`, `scripts` and `vite.config.ts` type checks
  (`tsconfig.json`, `strict` with `noUnusedLocals` and `noUnusedParameters`).
- `node scripts/check-comments.mjs`: the interface's comments are there (see "The comment check"
  below).
- `vitest run`: the interface tests and the scripts' tests pass (see "Interface tests" below).
- `vite build`: the interface builds into `dist/`.
- `scripts/check-bundle.sh`: the interface loads less than its limit up front (see "The bundle
  check" below). It reads what `vite build` just wrote, so it comes after it.
- `cargo fmt --check`: the Rust is formatted.
- `cargo clippy --workspace --all-targets -- -D warnings`: no clippy warning anywhere, tests and
  benches included.
  Beyond clippy's defaults, the workspace denies `large_futures` (`[workspace.lints.clippy]` in
  `Cargo.toml`, which every member takes with `[lints] workspace = true`): an awaited future over
  16 KB (clippy's default threshold, so there is no `clippy.toml`) fails the step. A command's
  future is built on the stack of the thread that delivered the call, on Windows the main
  thread; see "Operations' futures are boxed" in `docs/architecture/writes.md`. Fix a finding
  with `Box::pin` where the future is made; an `#[allow]` needs a comment saying why.
  The lint sees only futures that are awaited. It does not see a command's own top-level future,
  which Tauri's macro builds and moves into `spawn`, nor a future handed to `spawn`, nor large
  locals held across an await. What guards those on Windows is the exe check
  (`scripts/check-windows-exe.mjs`, see "The main thread's stack" in `docs/develop/windows.md`),
  which fails on any stack frame over 256 KiB in the built `perseus.exe`.
- `node scripts/third-party-notices.mjs --check`: the committed third-party notices file is what
  the dependencies make it (see "The third-party notices" below). It runs `cargo metadata
  --offline` for each target the app is built for (the two Mac targets and
  `x86_64-pc-windows-msvc`), which reads the registry sources cargo fetches, so it comes after
  clippy, which fetches what the host's build needs, in the half where no other cargo runs beside
  it. A package only another target needs takes a `cargo fetch` first.
- `cargo test --workspace`: the Rust tests pass (those marked `#[ignore]` aside), the bindings
  check among them (see "The generated bindings" below).

The script's header says why the halves can run side by side: "A debug build does not embed dist/,
so neither half reads what the other writes." The rust half runs its steps one after another,
"since clippy and test share target/'s lock".

### How it reports

- Within a half, the steps run in order and the half stops at its first failing step. Each later
  step of that half prints `not run`. The other half runs to its end.
- Each step prints one line as it ends: its half, `ok` or `FAILED`, its wall time, its command.
- Each half writes its output to its own log, in a folder made under `$TMPDIR` (or `/tmp`) named
  `perseus-check.XXXXXX`. A passing run removes the folder. A failing run keeps it.
- A run that ends (not one that is interrupted) prints the test counts it found: Vitest's
  `Test Files` and `Tests` lines, each cargo `test result:` line, and a total of the cargo lines'
  passed, failed and ignored.
- When a half failed, its whole log is printed, then the failed steps by name, last.
- Exit status 0 means every step passed.
- Ctrl-C or TERM stops every process the check started, at any depth, starts no further step, and
  ends with "check: interrupted; every process it started is stopped" (exit 130 or 143).

`scripts/check.sh --self-test` runs the runner over stub steps, with no build, and prints
`self-test PASS`. `scripts/check.test.ts` runs that self-test and the interrupt tests from Vitest.

### The comment check

`scripts/check-comments.mjs` checks that every `.ts` and `.tsx` file under `src/` opens with a
comment, and that each declaration its rule names has a comment of its own:

- every top-level function, class, `const`, type alias, interface and enum, exported or not;
- every member of an exported interface, object type (nested ones included) or class that starts
  a line of its own;
- every `export default` of an expression.

A comment counts when it ends on the declaration's line or the line before (a blank line in
between detaches it) and says something: a tool directive, an empty comment or a divider of
punctuation is not one. What it does not look at, as its header says:

- test files and `src/test/` are checked for their header only;
- the generated `src/ipc/bindings.ts` is skipped;
- a member that shares its line with code before it (the declaration's comment describes it);
- types: it parses each file and reads no types.

It prints one line per finding (`path:line: <kind> <name> has no comment`, `path: does not
parse`, or a stale entry of its list of files not yet documented), then their count and the
number of files read. It exits 1 when there is a finding or no file to read, so any finding fails
`npm run check`.

Run it alone:

```sh
npm run check:comments
```

## Interface tests

`npm test` runs `vitest run`. To run one file: `npx vitest run <file>`.

### Where they live

A test file sits beside the code it tests and is named `<name>.test.ts` or `<name>.test.tsx`:
in `src/`, in `src/features/<subject>/`, in `src/measure/`, in `src/styles/`, and in `scripts/`
(the tests of the shell scripts).

### The two projects

`vite.config.ts` splits the test files into two Vitest projects:

- `node`: the files listed in `nodeTests`. They touch no DOM and import nothing that does or that
  branches on whether a `document` or `window` exists, so they skip jsdom's set-up. "A file goes
  here only when its whole import chain was read."
- `dom`: every other test file, under jsdom. A new test file lands here unless it is added to
  `nodeTests`.

No `setupFiles` is configured: a test file imports the stand-ins it needs.

### How commands are stood in for

Tests do not reach the Rust side. They replace `src/ipc/bindings.ts` with `vi.mock`.

- `src/test/bindings.ts` is the one stand-in for tests that mount the whole app. It reads the
  command and event names from `src/ipc/bindings.ts` itself and makes each command a `vi.fn`, so
  a command added to the core needs no edit here. `resetBindings()` gives each command a quiet
  answer (an empty session, an unborn repository, no status, no prompts); a test then changes the
  answers that matter to it. `emit(name, payload)` sends an event to its listeners. Use it as its
  header says:

  ```ts
  vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);
  ```

- A test of one module can stand in for only the commands that module calls, with `vi.hoisted`
  (for example `src/features/working/useWorkingRow.test.tsx`).
- `src/test/headOid.ts` answers a stand-in `commands.headOid` from what the stand-in `refsList` is
  set to answer, without calling it.
- `src/test/clock.ts` (`passArming`) moves `Date` past the arming delay of the dialogs shown.

More on the interface's tests, including the performance tests that time only with
`PERSEUS_PERF=1`, is in [../architecture/interface.md](../architecture/interface.md) ("Tests and
stand-ins").

## Rust tests

`cargo test --workspace` runs them, except those marked `#[ignore]` (below). The parts:

### The core's integration tests: one program

`crates/core/tests/it/` is one test program, `it`. Its `main.rs` says why: "one build and one link
for all of them, in place of one program per file". Each file in the folder is a module of it.

- Run one file's tests by filter:

  ```sh
  cargo test -p perseus-core --test it <module>::
  ```

  For example `cargo test -p perseus-core --test it index_ops::` runs the tests in
  `tests/it/index_ops.rs`.
- Add a test file: write `tests/it/<module>.rs`, then add one line `mod <module>;` to
  `tests/it/main.rs`. "Everything else lives here: a new file is one `mod` line below."
- `main.rs` brings in the shared helpers with `#[path = "../common/mod.rs"] mod common;`, so a
  test file reaches them as `crate::common`.

### The five programs kept on their own

A file whose tests need a process of their own stays a program beside `it`. `main.rs` gives the
four reasons: "they set this process's environment, end every child of the process, count its
open descriptors, or need the automatic resolution library's one parse cache to themselves". Each
file's header says which:

| Program | Why it is on its own |
| --- | --- |
| `tests/exit.rs` | The exit hook "ends every registered child of this test process". |
| `tests/terminal.rs` | The terminal tests "run one at a time ([`SERIAL`]) so descriptor counts are this test's own". |
| `tests/active_remote_global.rs` | "it points this process's `GIT_CONFIG_GLOBAL` at the test's file, so the core's in-process reads see it, and no other test may share that." |
| `tests/undo_remote_global.rs` | The same: it points this process's `GIT_CONFIG_GLOBAL` at the test's file. |
| `tests/auto_resolve_cache.rs` | "the cache is one per process, and no other test may fill it meanwhile." |

Run one with `cargo test -p perseus-core --test <name>`, for example `--test terminal`.

### `tests/common/`: `TestRepo` and the clean Git environment

`crates/core/tests/common/mod.rs` holds `TestRepo`: "a real Git repository in a temporary folder,
built with the `git` on `PATH`", removed on drop. `TestRepo::new()` makes an empty repository on
branch `main` with a test identity and commit signing off. `repo()` opens it through the core with
`Repo::open_isolated`, so the developer's global configuration cannot change an in-process read.
`writer()` and `runner()` give the repository's `RepoWriter` and `GitRunner`. The file also holds
helpers for bare repositories and clones, hooks, and local HTTP listeners on 127.0.0.1.

The rule for the core's integration tests, the askpass tests, the app crate's tests, the fixtures
tool and its test: each Git they start gets an environment built from nothing, not from the test
process's environment (for the app crate's tests, with the limit given below under
`test_git.rs`). The list is in
`crates/core/tests/common/clean_git_env.rs`, one function, `clean_git_env(home, global_config)`:

| Variable | Value |
| --- | --- |
| `PATH` | this process's, so `git` is found |
| `HOME` | `home`, a folder of the test's own |
| `XDG_CONFIG_HOME` | a folder under `home` that is never made |
| `GIT_CONFIG_GLOBAL` | `global_config`: a file of the caller's own, or `/dev/null` |
| `GIT_CONFIG_NOSYSTEM` | `1` |
| `GIT_TERMINAL_PROMPT` | `0` |
| `GIT_ALLOW_PROTOCOL` | `file` |
| `LC_MESSAGES` | `C` |

"Nothing else of the person's (a `GIT_DIR`, `GIT_SSH_COMMAND`, `GIT_TRACE`, an askpass program, a
proxy, their own `HOME`) is in it." The file uses the standard library only, so other places
include it by path: `tests/common` (the core's integration tests and the askpass tests), the
core's unit tests (`crates/core/src/test_env.rs`), the app crate's tests
(`src-tauri/src/test_git.rs`), the fixtures tool (`crates/fixtures/src/main.rs`) and its test
(`crates/fixtures/tests/generate.rs`).

In `common/mod.rs`, `git_env` builds that list, `TestRepo::clean_env` is the environment of every
Git the repository's helpers, writers and runners start, and `git_command` and `git_output` serve a
Git a test starts outside a `TestRepo`. A test that needs more names it at the call with
`TestRepo::clean_env_with`. Two opt-outs widen `GIT_ALLOW_PROTOCOL`: `ALLOW_LOCAL_HTTP`
(`file:http`, for a local HTTP listener; never `https`) and `ALLOW_STAND_IN_SSH` (`file:ssh`, for a
stand-in `ssh` that connects nowhere).

The hostile-environment test is `a_test_s_git_never_sees_the_developer_s_environment`
(`crates/core/tests/it/helpers.rs`). It runs the test program again as a child whose own
environment holds "the developer's worst": `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`,
`GIT_SSH_COMMAND`, `GIT_TRACE=1`, askpass programs, proxies, configuration passed in variables,
`SSH_AUTH_SOCK`, and a global configuration with an alias, `core.hooksPath`, a required
`filter.lfs`, a `user.name`, `status.showUntrackedFiles=no` and a `core.excludesFile`. Every hostile
value carries one mark, so one search finds any that got through. The helpers' Git, the writer's
Git, both status routes, the in-process reads and `Repo::init` must see none of it. Its comment
names what it does not cover: "a repository the core opens itself inside a write (a clone's result,
a worktree read), which reads this process's environment as the app's does."

### The app crate's tests: `src-tauri/src/test_git.rs`

The app crate's tests are not built on `TestRepo`. They take the same list from
`src-tauri/src/test_git.rs`: `git_env` and `git_env_with` give it as a map, for a Git a test
starts and for the environment a test hands the writer; `git` and `git_with` start `git` with that
map only (`env_clear` first). `IDENTITY` is a fixed author and committer for a test whose Git
commits. Two tests in that file keep the rule:

- `a_test_s_git_never_sees_the_developer_s_environment` runs the test program again as a child whose
  environment holds, among others, a `GIT_DIR`, a `HOME` and a global configuration with a marked
  `user.name` and an alias, `GIT_TRACE=1`, `GIT_SSH_COMMAND`, `GIT_ASKPASS` and configuration passed
  in variables; the helpers' Git sees none of it.
- `only_this_helper_starts_git_and_no_test_copies_the_process_environment` searches the crate's
  `src/` and fails when a file other than `test_git.rs` holds `Command::new("git")` or
  `env::vars()`.

The known limit, named in the first test's comment: the app's own code under test "opens
repositories reading this process's environment, as the app does". A test that opens a repository
through `AppState::open` reaches `Repo::open` (`src-tauri/src/state.rs`; `open_saved` and the check
for lost tabs call it too), and `Repo::open` reads the developer's system, global and XDG Git
configuration in-process (`Repo::open_isolated`, which reads none of them, is what some tests in
`state.rs` and `commands/read.rs` call when they open a repository themselves). The rule covers
the Git the helpers start and the environment a test hands the writer, not every Git the app's
code starts: a test that makes its `AppState` with `platform::locate_git()` runs
`git --version` with the test process's environment.

### Ignored tests

Some tests are marked `#[ignore]` and do not run in `cargo test --workspace`:

- timing tests that need the fixtures from `npm run fixtures` or a release build (in
  `tests/it/index_ops.rs`, `read_refs.rs`, `diff.rs`, `refs_timing.rs`); `refs_timing.rs` says to
  run it "on demand with --ignored --nocapture";
- tests a parent test runs in a child process of its own; their reason names the parent ("run by
  … in an isolated child", "… in a clean child", "… in a child", or "run only by …"). In
  `tests/it/` the parent finds the child's name with `common::test_name`. They are meant to
  run under their parent, not alone.
- the automatic resolver's slow depth tests (`crates/core/src/resolve/depth_tests.rs` and
  `depth_hidden_tests.rs`: depth hidden in strings and comments in every ending, at the size cap,
  and the vendored library's depth counter on the production stack). After any change to the
  vendored crates (`vendor/`) or to `crates/core/src/resolve/`, run
  `cargo test -p perseus-core --lib resolve:: -- --ignored`. The measurements in
  `depth_tests.rs` (`measure`, `measure_counted` and others) run only with
  `PERSEUS_DEPTH_MEASURE=1` set.

### The feature `test-support`

`crates/core/Cargo.toml` declares `test-support = []`. Code under
`#[cfg(any(test, feature = "test-support"))]` or `#[cfg(feature = "test-support")]` is compiled
only into builds that use the dev-dependencies (tests, benches, examples): the local GitHub test
server and `Endpoints::local`, test-only
counters (the watcher's, for example), and seams such as `GitRunner::force_sign_in_for_tests`.
It is turned on as a dev-dependency by the app crate, by the askpass crate ("The test seams
(forced eligibility, an expected question for a local listener)"), and by the core for its own
integration tests ("read the test-only counters"). The manifest's comment: "never enabled in a
build of the app".

### Unit tests and the other crates

- The core's unit tests are `#[cfg(test)] mod tests` blocks inside `crates/core/src/`. Their Git
  gets an environment built from nothing, in almost every case the same list through
  `crates/core/src/test_env.rs`; one unit test in `steps/refs.rs` builds a shorter list of its own
  with `env_clear`.
- The app crate's tests are `#[cfg(test)]` modules in `src-tauri/src/` (`lib.rs`, `measure.rs`,
  `settings.rs`, `state.rs`, `prompts.rs`, `auto_fetch.rs` and several of `commands/`). Run them
  with `cargo test -p perseus --lib`. The binary has no tests (`test = false`).
- `crates/askpass/tests/` holds four programs: `push_denied.rs`, `remote_prompt.rs`,
  `roundtrip.rs`, `sign_in.rs`.
- `crates/fixtures/tests/generate.rs` runs the real `perseus-fixtures` binary at small sizes and
  checks the repositories it writes (see [fixtures.md](fixtures.md)).

## The generated bindings

`src/ipc/bindings.ts` is generated from the Rust commands and types by tauri-specta. Its source is
`specta_builder` in `src-tauri/src/lib.rs`. How it works and what crosses is in
[../architecture/layers.md](../architecture/layers.md) ("The generated bindings").

- The test `bindings_are_current` (in `src-tauri/src/lib.rs`) exports the bindings to a temporary
  file and fails when the committed file differs: "src/ipc/bindings.ts is stale: run `npm run
  bindings`". It runs in `cargo test --workspace`, so `npm run check` fails on stale bindings.
- `npm run bindings` is `node scripts/bindings.mjs`, which runs
  `cargo test -p perseus --lib bindings_are_current` from the repository root with
  `UPDATE_BINDINGS=1`. With `UPDATE_BINDINGS` set, the test writes the file instead of comparing
  it. A Node script, so the command also runs where npm's shell is `cmd.exe` (Windows).

Regenerate and commit the file whenever what the interface sees changes: a command added, removed
or renamed in `specta_builder`, a command's arguments or result, an event in `events::all()`, or a
type that crosses (a field, a variant, a doc comment, since the Rust doc comments become the
TypeScript ones).

## The third-party notices

`src-tauri/resources/THIRD-PARTY-NOTICES.txt` lists the third-party packages whose code ships in
the app, each with its licence, its source address and every licence and notice file found in its
folder (the folders of tests, examples, benches, fuzzing, documentation and nested packages left
out; symbolic links never read). The Rust list is an upper bound: cargo's resolve graph unifies
features across the workspace, so it can name a crate that the app's build does not compile or the
linker leaves out. One file serves every system: the graph walked is the union of the targets'
(`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc`), so the macOS bundle
also lists the Windows-only crates. The app bundle carries the file. It is generated by
`scripts/third-party-notices.mjs` and committed, like the bindings, so a fresh clone builds without
generating it. What the script counts as shipped, and how it writes the file, is in its header.

- `npm run notices` writes the file.
- `node scripts/third-party-notices.mjs --check` writes nothing. It exits 1 when the committed file
  differs from what it would write: "third-party-notices:
  src-tauri/resources/THIRD-PARTY-NOTICES.txt is out of date; run `npm run notices` and commit
  it" (or "is missing"). It exits 2, with one line, when it cannot make the list: no
  `node_modules` or a copy not at the version `package-lock.json` locks (run `npm ci`),
  `cargo metadata --offline --locked` failing (a registry source not yet fetched: run
  `cargo fetch`; or `Cargo.lock` out of date), a licence file over the 1 MiB cap, or any read
  error. The rust half of `npm run check` runs it.
- `node scripts/third-party-notices.mjs --bundle` builds the interface into
  `target/notices-bundle`, prints every package that owns code in it, and exits 1 when one is not
  in the list. It is how the build tools the script adds (vite, rolldown, tailwindcss) were
  found; run it after a change to the build.

Run `npm run notices` and commit the result whenever a dependency changes: a crate or an npm
package added, removed or updated (`Cargo.lock`, `package-lock.json`), or a vendored crate's
licence files. `scripts/third-party-notices.test.ts` tests the script's parts on made-up inputs,
and runs it in temporary folders under `target/`.

## The bundle check

`scripts/check-bundle.sh [dist-dir]` (default `dist`) limits what the interface loads up front. It
reads `index.html` and adds up the sizes of what it loads at start: each local `<script>`, and each
`<link>` with `rel="stylesheet"` or `rel="modulepreload"`. Lazy chunks are not counted.

- The limit is `LIMIT = 1_500_000` bytes. The check fails when the total is 1,500,000 bytes or
  more: "check-bundle: initial bundle is <n> bytes; limit is under 1500000".
- It prints each file's size and the total.
- Without `index.html` it fails: "run vite build first".

`vite.config.ts` puts React in a chunk of its own that is preloaded with the entry, "so the initial
bundle check still counts it". `scripts/check-bundle.test.ts` tests the script on a made-up
`dist/`.

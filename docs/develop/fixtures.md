# Fixtures

The fixtures are the benchmark repositories the speed gates measure against. The tool that writes
them is `perseus-fixtures` (`crates/fixtures/src/main.rs`): "A build tool, not part of the shipped
app."

## Making them

```sh
npm run fixtures
```

`package.json` defines it as:

```sh
cargo build --release -p perseus-fixtures && target/release/perseus-fixtures history target/fixtures/history && target/release/perseus-fixtures tree target/fixtures/tree
```

So the fixtures are written to `target/fixtures/history` and `target/fixtures/tree`. `target/` is
in `.gitignore`.

The tool's command line, as its usage text gives it, with each option's default:

```text
perseus-fixtures history <dir> [--commits 100000] [--merge-ratio 0.2] [--max-live 30] [--refs 2000] [--seed 1]
perseus-fixtures tree <dir> [--files 50000] [--depth 6] [--modified 200] [--seed 1]
```

These are errors, printed after `perseus-fixtures: `, with exit status 1: a kind other than
`history` or `tree` or a missing `<dir>` (the usage text), an unknown option, an option given twice,
an option with no value, a value that does not parse (`--<name>: invalid value …`), and a value
out of range.

## The two repositories

### `history`: 100,000 commits

With the defaults it holds:

- 100,000 commits (`--commits`, at least 2). The first, "Initial commit", adds every file.
- 400 source files, 16 modules of 25 files each, at `src/<module>/part_NN.rs`, each a line with its
  path and 40 lines of constants, plus the text file `data/big.txt` of 1,000 lines.
- Branches that fork and merge: `--merge-ratio` is the share of commits that are merges (0.2; at
  most 0.45), with at most 30 branches open at once, `main` included (`--max-live`, at least 2).
  Feature branches are named `feature/<topic>-<n>`. A merge never takes `main` as its source.
- Each ordinary commit makes one to three changes to source files picked at random.
- Halfway (commit number `commits / 2`), the commit "data: regenerate big table" on `main` rewrites
  `data/big.txt` to 2,000 lines: 500 lines removed and 1,500 added. It is tagged
  `fixture/diff-2000`.
- 2,000 references in all (`--refs`; more than `--max-live`, at most `--commits` + 1): each branch
  still open, the tag `fixture/diff-2000`, then merged branches left behind and release tags
  `v<x>.<y>.0` up to the total.
- One pack (`git repack -a -d`, then `git prune --expire=now`) and no commit-graph file, "as a fresh
  clone has", and a checkout of `main` (`git reset --hard`).

What it is for: the graph bench and `scripts/measure-scroll.sh` (100,000 commits to walk and lay
out), the diff bench and the scroll run's diff timing (the tagged 2,000-line diff), the forecast and
references benches, and the timing tests in `crates/core/tests/it/read_refs.rs` and
`refs_timing.rs` (which reads `tree` too).

### `tree`: 50,000 files

With the defaults it holds:

- One commit, "Add tree fixture", of 50,000 files (`--files`, at least 1) in folders up to 6 levels
  deep (`--depth`, at least 1). The first file is at full depth, so the depth is exact. Folders are
  named `d<level>_<n>`, files `file_NNNNN.<ext>` with an extension from `rs`, `ts`, `md`, `json`,
  `txt`.
- Each file holds its path and eight fixed lines.
- After the checkout, 200 files (`--modified`, at most `--files`) are changed on disk: the line
  "modified by perseus-fixtures" is appended. They are not staged.

What it is for: the status bench (on the shared fixture, read only), the undo bench and
`scripts/measure-stage.sh` (each on a private copy, for the writes), the diff bench's unstaged
worktree line, the `watch_memory` example, and the timing test in
`crates/core/tests/it/index_ops.rs`.

The disk size of each repository is not written anywhere in the code.

## Deterministic

The tool's header: "Both fixtures are written through one streamed `git fast-import` with fixed
dates and seeded content, so a seed always yields the same hashes."

- **Fixed authors.** Commits are spread over six made-up authors with `example.com` addresses
  (`AUTHORS`). The committer is the author.
- **Fixed times.** The first commit's author and committer time is `START_TIME` = 1,700,000,000
  seconds since 1970, in `+0000`. Each later commit is one minute after the one before. The tree
  fixture's one commit is at `START_TIME`.
- **Seeded choices.** Every random choice (authors, branches, merges, files changed, paths,
  extensions, which files are modified) comes from one SplitMix64 generator seeded by `--seed`:
  "small, seedable, and stable across platforms and releases".
- **Computed content.** File contents are a fixed hash of their inputs (`hash3`), so the same
  file, line and version give the same bytes.
- **A clean Git.** Every Git the tool starts gets an environment built from nothing
  (`clean_git_env`, the list the core's tests share; see [checks.md](checks.md)) with `HOME` at the
  folder being built and no global configuration. "Nothing of the person's (a `GIT_DIR`,
  `GIT_INDEX_FILE`, their configuration, attributes or ignore rules) can change a fixture."

`crates/fixtures/tests/generate.rs` runs the real binary at small sizes and checks the result:
`history_is_deterministic_for_a_seed`, `history_matches_requested_shape`,
`history_has_a_tagged_2000_line_text_diff`, `history_keeps_live_branches_within_max_live`,
`history_is_one_pack_without_commit_graph`, `tree_has_requested_files_and_modifications` and
`existing_fixture_is_kept`.

## How a fixture is written

`generate` in `crates/fixtures/src/main.rs`:

1. When `<dir>` already holds a repository whose HEAD resolves, it prints "<dir> already exists,
   skipping" and does nothing. A fixture is not rewritten: to make one again, remove its folder
   first.
2. When `<dir>` exists, is not empty and is not such a repository, it stops: "<dir> exists but is
   not a fixture repository; remove it first". An empty `<dir>` is removed.
3. It builds the fixture in `<dir>.partial` (removing an old one first), starting with
   `git init --quiet --object-format=sha1 --initial-branch=main`.
4. When the build is done it renames `<dir>.partial` to `<dir>` and prints how long it took.

## Nobody writes inside them

The fixtures are shared by the benches, gates and timing tests that read them, and their numbers
assume the repositories as the tool wrote them. Run no Git command that writes (`add`, `commit`,
`checkout`, `reset`, `stash`, `gc` and the like) inside `target/fixtures/*` by hand.

The code keeps to this:

- The status bench "fails if the index file changed".
- The undo bench and `scripts/measure-stage.sh` work on a private copy: "the shared fixture is
  never written".
- The timing test in `tests/it/index_ops.rs` reads the tree fixture only with Git reads run with
  `GIT_OPTIONAL_LOCKS=0`, and copies it: "The shared fixture is read-only".

The graph bench writes its own second repository at `target/fixtures-upstreams`, beside the
fixtures, not inside them.

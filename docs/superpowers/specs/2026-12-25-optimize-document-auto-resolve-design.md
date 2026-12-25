# Optimizations, code comments, documentation and automatic conflict resolution: design

Date: 2026-12-25. Status: the owner asked for all four and said not to stop for questions;
every choice below that the owner did not state is marked **my call** and can be corrected.

## Intent

The owner's words: "run codebase optimizations. All code needs to be well documented. Then
i need you to write full documentation for everything. Then I need you to implement diff
tool that automatically resolves your conflicts where possible. Use any 3rd party MIT open
source tool that you find. for diff tool you can use something like
https://github.com/ivankovic/omnidiff". Also: all work ends up in `main`, tests and
verifications run at the end of the changes, work runs in parallel, and everything is
cleaned up afterwards.

memegit's promise is that it is quick. Nothing here may make it slower to launch, to
scroll or to act, and nothing may weaken a safety rule the app already keeps.

## Goals

1. The app is measurably leaner: less work on the paths a person feels, less dead and
   duplicated code, a smaller launch bundle and release binary where that is free.
2. Every file, type and function says what it is for, and a lint keeps it that way.
3. `docs/` explains the whole app to a user and to a developer.
4. When a merge, rebase, cherry-pick, revert or pull stops with conflicts, the app
   resolves the files it safely can, shows what it did, and leaves the rest untouched.

## Non-goals

- No new feature other than automatic conflict resolution. No restyle.
- No resolution by a language model, by a network service or by guessing.
- No resolution of a conflict inside a file that also holds a real conflict (see limits).
- The 21 accepted limits of the backlog (group R) stay as they are: each needs the
  owner's decision.

## Anti-goals (a result that works but is a failure)

- An automatic resolution that is committed without the person having seen it.
- A file the person edited being overwritten, or a conflict that cannot be put back.
- A speed claim without a number; an optimization that changes what the person sees.
- Comments that restate the code; documentation that describes what the app does not do.

## Constraints

- Third-party code must be MIT (dual `MIT OR Apache-2.0` counts). Every added crate's
  license is listed in `THIRD-PARTY-NOTICES.md`.
- The app's rules hold for new code: no network, no process other than Git, no file
  written outside what the person asked for, no environment read by a library, nothing
  started at launch; a path from the interface is acted on only when it is byte for byte
  one the core has just listed; names and text from a repository reach the screen only
  through the app's rule for showing names; a write goes through the write gate.
- The owner's check rule: builders run targeted tests only; one full check runs after
  everything is merged.
- Nothing is pushed.

## Approaches to automatic conflict resolution

1. **`omnidiff` (the owner's example).** Not usable: its license is AGPL-3.0-only, and it
   compares two files; it has no three-way merge.
2. **`weave-core` 0.7.0 (MIT OR Apache-2.0).** Merges by function, class and key on
   tree-sitter syntax trees, and falls back to a line merge elsewhere. A throwaway trial
   (53 cases against `git merge-file`) found: every added crate is permissively licensed;
   weave resolved 26 cases cleanly where Git resolved 16; every order-sensitive insert
   stayed a conflict; identical output over repeated runs; no panic; 3.4 ms for a
   200-line file, about 45 ms for 3,000 lines. Costs and faults: as published it adds
   83 MB to the binary (all grammars), reads five environment variables, can write a disk
   cache when one of them is set, and gave one wrong clean answer (two enum variants with
   the same explicit value) and four arguable ones.
3. **`diffy` (MIT OR Apache-2.0) with rules of our own.** A line merge, 34 KB. It resolves
   little that Git does not; the rules would be ours to invent and prove.
4. **`merge-engine` 0.1.0 (MIT).** First release, a genetic search stage, no documented
   limits.

**Chosen: 2, behind guards** (my call; the owner named the kind of tool, not the tool).
It is the only candidate that resolves more than Git and declines when order matters.
The guards below close each fault the trial found.

## Automatic conflict resolution: the design

### The library, as embedded

- `weave-core` 0.7.0 and its dependency `sem-core` 0.29.0 are copied into `vendor/` and
  used through `[patch.crates-io]`, at exactly those versions, with three changes listed
  in `vendor/README.md`: weave-core asks sem-core for the `grammar-core` feature only
  (TypeScript, TSX, JavaScript, Python, Go, Rust, Java, JSON, TOML, YAML and the other
  built-in data formats; this drops libgit2, rayon and memory mapping, and the cost falls
  from 83 MB to about 10 MB); sem-core's parse cache takes a fixed setting (in memory
  only, never on disk) and reads no environment variable; the two debug environment
  reads are removed. Their license files stay with the copies.
- The app calls `entity_merge_fmt` with plain Git-style markers and a host that grants
  nothing. It never calls `validate_merge` (which reads files) and never grants the
  line-merge host (which starts a process).
- Adding a language later is one feature name in `vendor/weave-core/Cargo.toml`.

### When it runs

- Setting **Resolve conflicts automatically**, on by default (my call: the owner asked for
  automatic).
- On: when an operation the app ran stops with conflicts, the app resolves at once.
- Off, or for a conflict the app did not start (begun in a terminal, or found when the
  repository opens): nothing happens until the person presses **Resolve automatically**
  in the conflict view.

### Which files

A file is tried only when all of these hold: the index holds it as changed on both sides
or added on both sides, every stage is a regular file; each side is valid UTF-8 and at
most 300 KB; its extension has a grammar and is not one the library declines; the file in
the working tree is a regular file inside the repository, reached through no symbolic
link. Delete-against-change, renames, submodules, symbolic links and binary files are
never tried. At most 200 files and 5 seconds per run; the rest stay for the person.

The three versions are read from the index's stages in-process. Conflict markers in the
working file are never parsed for this.

### When a result is taken

The library's answer is written only when every one of these holds; otherwise the file is
left exactly as Git wrote it:

1. The library reports no conflict, no warning, and did not fall back to a line merge.
2. No input and no output holds a line that reads as a conflict marker.
3. The output's line endings and final-newline state are those of the person's side; an
   added final newline is taken off again; if they cannot be made to match, no result.
4. The output parses without a syntax error, when both sides parsed without one.
5. Neither side's change is whitespace only.
6. No enum was merged from both sides, and no type carrying a layout attribute.
7. The merge did not panic (caught) and stayed within the time limit.

### What the person sees

- The conflict banner says how many files were resolved, for example "3 of 5 files were
  resolved automatically. Look at them, then accept."
- Each such file carries a mark in the conflict list. Opened, it shows the merged text,
  the two sides beside it as today, and one line per thing kept ("Kept both: function
  `a` (yours), function `b` (incoming)").
- **Accept** marks one file resolved; **Accept all** marks every automatically resolved
  file. Until then Git still holds the file as conflicted, so Continue cannot commit it.
  (My call: the person asked for automatic; a syntax-aware merge can be wrong where Git
  is merely stuck, so the last step stays a press.)
- **Put the conflict back** restores the file's bytes from before the resolution. It
  asks first when the file changed since.
- A file the app could not resolve looks exactly as it does today.

### What is kept

Before a file is written, its bytes are saved under the repository's git directory
(`memegit/auto-resolve/`), with a record of what was written (a hash) and what was kept
from each side. The record is read as untrusted input: a path in it counts only when it
is one of the conflicted paths the core has just listed. The saved bytes and the record
are removed when the file is accepted or put back, and all of them when the operation
ends. The parse cache is cleared after each run.

### Limits (stated in the documentation)

- A file is resolved whole or not at all: one real conflict leaves the whole file to the
  person.
- Languages outside the built-in set get Git's result, as today.
- A clean merge can still be wrong in meaning (two functions that each compile and do
  not belong together). That is why accepting is a press.

## Codebase optimizations: the design

1. **Measure first:** the benchmark gates, the four launch gates, the launch bundle and
   the release binary, on `main` after the backlog's full check.
2. **Find by reading:** three read-only audits (core, app layer and build, interface)
   list work that is not needed on felt paths, size, dead code, duplication, and
   structure that blocks those, each with evidence and a way to count the gain.
3. **Build:** the audits' findings and the backlog's 38 cleanup entries, split among
   parallel builders by files. Behaviour does not change. Each speed change carries a
   count or a benchmark line before and after. No check, confirmation, redaction or undo
   cover is weakened.
4. **Measure again** and report both columns.

## Code comments: the design

- Every source file opens with what it is for. Every type, function, constant and field
  outside tests has a comment that says what it is for and the rule it keeps, not what
  the next line does. Existing comments that are true stay.
- Kept by lints (my call): Rust `missing_docs` and
  `clippy::missing_docs_in_private_items` on non-test code, as errors in the check; for
  TypeScript a small script in the check that fails on a file without a header or a
  top-level declaration without a comment.
- The pass changes comments only. Each builder proves it: the compiled output and the
  tests' results are unchanged.

## Documentation: the design

`docs/` in Markdown, linked from `README.md` (my call on shape):

- `docs/user/`: one page per feature as the person meets it (repositories and tabs, the
  graph, changes and commits, branches, remotes, GitHub sign-in, pull requests,
  worktrees, stashes and tags, rebase, conflicts and automatic resolution, undo, the
  terminal, settings, shortcuts, notifications), and troubleshooting.
- `docs/architecture/`: the layers and what crosses between them, state and events, the
  watcher, the graph store, the write gate, the undo engine, the GitHub client, and the
  security model (every rule the app keeps, with the reason).
- `docs/develop/`: building, running, the checks, benchmarks and launch gates, fixtures,
  conventions, how to add a command, how to add a language to automatic resolution.
- `docs/reference/`: every command the interface can call, every event, every setting,
  every Git configuration key the app reads or writes.
- `THIRD-PARTY-NOTICES.md`.

No screenshots: the pages describe screens in words. Every statement is checked against
the code by a reviewer who did not write it.

## Order

1. The backlog's last branch merges; one full check on `main`.
2. In parallel: the optimization builders, and the conflict resolution builder (its files
   are its own: `vendor/`, a new core module, the conflict commands, the conflict view,
   one setting).
3. In parallel, after those merge: the comment builders by area, and the documentation
   writers (they only add files under `docs/`).
4. One full check, the benchmark gates, the launch gates; worktrees and branches removed.

## Left to the builders

Names of modules, commands and types; the exact sentences (in the app's plain style);
where in Settings the switch sits; how the syntax check in rule 4 reaches a parser; how
the split of optimization work follows the audits.

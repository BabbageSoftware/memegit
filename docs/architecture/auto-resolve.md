# Automatic conflict resolution

When a merge, rebase, cherry-pick or revert stops with conflicts, the core can merge each
conflicted file again, by function, class and key, from the three versions in the index. It
uses the vendored `weave-core` library behind a set of guards, writes only the files every guard
accepts, and leaves the rest as they are. A file it wrote stays conflicted in the
index until the person accepts it.

The code:

- `crates/core/src/resolve/pure.rs`: the merge and its guards. Three texts and a path in, a
  `Verdict` out; no file system, no Git, no environment.
- `crates/core/src/resolve/ops.rs`: the run, the read, accept and put back, on the repository's
  writer; every question to Git and every write.
- `crates/core/src/resolve/store.rs`: what a run keeps under the git directory.
- `crates/core/src/write/conflict_ops.rs`: the safe file write it shares with the conflict editor
  (`save_file_as`), the accept it shares with `conflict_mark_resolved` (`mark_resolved_in`), and
  the clean-up calls in continue, skip, abort and take.
- `src-tauri/src/commands/history.rs` (`conflict_auto_*`), `src-tauri/src/commands/misc.rs` and
  `src-tauri/src/settings.rs` (the setting).
- `src/features/conflicts/autoState.ts` (on the first screen) and `autoResolve.tsx` (loaded on
  first use), with the marks in `changes/ChangesPanel.tsx` and the panel slot in
  `conflicts/ConflictEditor.tsx`.

Nothing of it runs at launch, in the status read or in the references read (`resolve/mod.rs`).
The library's statics (`REGISTRY` in `pure.rs`, the library's own parser registry) are built on
the first resolve.

## One run, from the interface to the files

1. **The trigger.** `gatedWrite` (`src/features/layout/gatedWrite.ts`) calls its
   `onConflictStop` listener when a write answers `Conflicts`. `autoState.ts` sets that listener
   when it loads with the first screen. So only a write the app ran can start an automatic run:
   never a launch, a repository opened already stopped, or an operation started in a terminal.
2. **The setting.** `afterStop` in `autoResolve.tsx` loads the lazy module, reads
   `settings_get` at that stop, and runs only when `auto_resolve_conflicts` is true. A failed
   settings read is shown.
3. **What is sent.** `resolveAutomatically` does nothing when another write holds the gate (for
   an automatic run only). It leaves out every path with a draft or live edits in the conflict
   editor (`draftPaths`) and every path saved from the editor and not resolved (`savedEdits`):
   then it sends the other conflicted paths of the last status, and nothing at all when none is
   left or no status is known. With no such path it sends `null`: every conflicted file.
4. **The write gate.** The run goes through `gatedWrite` with the label `Resolving conflicts
   automatically`. For an automatic run, the core's refusal when nothing is stopped (a stash
   applied with conflicts answers `Conflicts` too) is taken quietly (`handled`: kind `GitFailed`,
   message starting `Conflicts are resolved automatically only while`). Any other failure is
   shown.
5. **The command.** `conflict_auto_resolve(id, paths, op_id)` runs
   `RepoWriter::auto_resolve(paths)` under `AppState::run_as_op`, then reports `Worktree`.
6. **The turn.** `auto_resolve` takes one write turn for the whole run. It is not a step: a
   run's undo is the saved bytes (see [Undo](#undo)). Inside the turn, `run`:
   1. `store::tidy`: removes the store left by an operation that ended elsewhere;
   2. refuses, with `Conflicts are resolved automatically only while a merge, rebase,
      cherry-pick or revert is stopped.`, when `read::status::in_progress` finds no operation;
   3. lists the conflicted paths from the index (`conflicted_paths`, in index order, each once;
      a path that is not UTF-8 is left out, since the interface could not name it back);
   4. keeps the paths asked for that are, byte for byte, in that list;
   5. loads the record and sets its stop (`store::stop_id`);
   6. tries each path in turn (`try_file`, below), then removes the store when the record is
      empty;
   7. empties the library's parse cache, on every way out (the `ClearCache` drop guard);
   8. writes one line to the operation log:
      `Resolved N of M conflicted files automatically; none is accepted yet.`, or, when a file
      is `NotTried::Cancelled`,
      `Resolved N of M conflicted files automatically before the run was cancelled; none is
      accepted yet.`
7. **The answer.** `AutoResolveRun { files, resolved }`: one `AutoFile { path, outcome }` per
   path looked at. `AutoOutcome` is `Resolved { kept, check }`, `Left { reason: LeftReason }`,
   `NotTried { why: NotTried }`, or `Failed { message }` (the error's message: the app's
   sentence, or for a failed Git command one redacted line of Git's; see
   [security.md](security.md#what-reaches-the-screen-and-the-log)). A cancelled run answers
   too ([Cancelling](#cancelling)).
8. **The interface.** `takeRun` keeps the run per repository, with the stop and operation numbers
   it was made at (`drafts.ts`), maps each reason to its sentence (`LEFT`, `NOT_TRIED`), and
   tells the failed files once in one notice, or a cancelled run as cancelled. Then
   `readAutoResolved` reads the list.

### One file (`try_file`)

In this order; the first that applies decides:

| Step | Leaves the file as | Counts against the file limit |
| --- | --- | --- |
| the index's three stages of the path (`stages_now`) cannot be read | `Failed` | no |
| a record entry of this path, of this conflict and still holding what was written | `NotTried::AlreadyResolved` | no |
| (an entry of another conflict, or changed since: removed, with its saved bytes, and the file tried again) | | |
| the name alone (`pure::kind_tried`): a lock or generated name, a declined ending, an ending with no checked grammar | `Generated`, `Declined`, `NoGrammar` | no |
| ours or theirs missing (`candidate`) | `NotTried::NotBothChanged` | no |
| a stage that is not a regular or executable file; no regular working file reached through no symbolic link, or one over the 8 MiB reading limit (`working_bytes`) | `NotTried::NotAFile` | no |
| a version over `MAX_SIDE_BYTES`, seen in its object header without reading it | `TooLarge` | yes |
| `git check-attr` (below) | `NotTextMerge`, `Generated`, `Converted` | yes |
| `git cat-file --filters` of ours or theirs differs from the stored blob | `Converted` | yes |
| `git merge-file` of the stages differs from the working file | `ChangedAfterConflict` | yes |
| `git merge-file` exits 129 | `GitTooOld` | yes |
| `pure::resolve_within` on the blocking pool | its `Verdict` | yes |
| the result's byte order mark or final newline differ from the working file's (`same_frame`) | `LineEndings` | yes |
| the turn's token fired, seen just before the write | `NotTried::Cancelled` | no |
| the write (below) | `Resolved`, `NotTried::Changed`, `NotTried::ReadOnly`, `Failed` | yes |

A Git command or an object read that fails makes the file `Failed`, with the app's sentence; the
run goes on with the next file. A Git command that fails as `Cancelled` makes it
`NotTried::Cancelled` instead, uncounted, and ends the run (see [Cancelling](#cancelling)).

Before `try_file`, `run` itself leaves a file:

- `NotTried::Cancelled`, every file once the run was cancelled, ahead of every reason below
  (see [Cancelling](#cancelling)).
- `AttributesConflicted`, every file, while any conflicted path's last component is
  `.gitattributes` (computed from the whole conflicted list, before the paths asked for are
  kept): the attributes that decide how each file is converted and merged cannot be trusted
  while that file holds markers. No Git command runs for any file.
- `GitTooOld`, every file after the first file left so.
- `NotTried::OverLimit`, once `MAX_FILES` (200) files counted against the limit.
- `OutOfTime`, once `TIME_LIMIT` (5 s) has passed. The limit is soft: a file already in the
  library when it passes runs to its end (the library cannot be stopped part way) and is then
  left as `OutOfTime`.

### Pure and not pure

`pure.rs` reads nothing and writes nothing: the path's extension picks the grammar, and nothing
is read from the path. Everything that touches Git or the disk is in `ops.rs` and `store.rs`:
the index and object reads (in-process, through `gix`), the four Git commands, the store, and the
working file's write. The Git commands run in the run's turn through the turn's runner, unlogged
(`GitCmd::unlogged`), with prompts refused (`Prompts::Refuse`), each path after `--` or in
`--path=`.

## The guards

### What Git is asked before a write

Git's own answer decides whether the merged text may be written as it is (`ops.rs` module
comment).

- **`git check-attr -z merge text diff binary linguist-generated filter working-tree-encoding
  conflict-marker-size -- <path>`** (`attributes`, `parse_attributes`):
  - `merge` anything but unspecified, `set` or `text` (unset, or a driver's name), `text` or
    `diff` unset, or `binary` set: `NotTextMerge`. Git does not merge the file as text.
  - `linguist-generated` set and not `false`: `Generated`.
  - `filter` or `working-tree-encoding` set: `Converted`. What is written differs from what is
    stored, or what is staged from what is written.
  - `conflict-marker-size`, a whole number above 0, else 7: the marker size for the next check.
- **`git cat-file --filters --path=<path> <blob>`** for ours and theirs (`converted`): when the
  bytes differ from the stored blob, Git converts the file when it writes it (line endings, an
  encoding, a filter), and the merged text, which is in the stored form, cannot be written as it
  is: `Converted`.
- **`git merge-file -p -q --object-id --diff-algorithm=histogram --marker-size=<n> <ours> <base>
  <theirs>`** (`git_left`): Git's own three-way merge of the stages. The code's comment says
  `merge-file` reads the repository's conflict style, and that histogram is the diff the `ort`
  merges use. Exit codes 0 to 127 are a conflict count; 129 is the usage exit of a Git that does
  not know an option, "older than 2.43": `GitTooOld`. For a file added on both sides the base is
  an empty blob, made with `git hash-object -w --stdin` from no input. `same_conflict` then
  compares the answer with the working file after each marker line (a run of exactly the marker
  size of `<`, `|`, `=` or `>`, alone or followed by a space and a label) is cut to its marker
  characters and line ending: the labels differ (Git names HEAD and commits, `merge-file` blob
  ids). Any other difference means the file was changed after the conflict, by hand or by another
  tool: `ChangedAfterConflict`.

With an older Git, the first `merge-file` answers 129 and every later file is left as
`GitTooOld` without being tried (`git_too_old` in `run`).

### The size caps

- `MAX_SIDE_BYTES` = 300 KiB per version (`pure.rs`). Its comment: "A 900 KB file costs the
  library about a second and 0.4 GB; 300 KiB stays near a tenth of a second." The run sees it in
  the object header (`find_header`) before reading a blob; `resolve_within` checks it again.
- The working file is read through `working_bytes` up to `MAX_DIFF_BYTES` (8 MiB), the app's
  reading limit; a larger one is `NotAFile`.
- `MAX_FILES` = 200 files counted per run and `TIME_LIMIT` = 5 s (`ops.rs`).
- `MAX_DEPTH` = 256: a version nested deeper in `(`, `[`, `{`, or with a line indented by more
  than 512 spaces or tabs, is `TooDeep`, left before the library sees it, since a stack overflow
  cannot be caught.
- `MAX_TREE_DEPTH` = 1,024 (`depth.rs`, the library's own `weave_core::MAX_MERGE_DEPTH`): a code
  version whose syntax tree is deeper is `TooDeep` too, and so is a file whose merge the library
  stopped at that depth. See [The depth guard](#the-depth-guard).
- `PARSE_BUDGET` = 2 s (`depth.rs`) for the guard's three parses together: past it the file is
  `TooSlow`.
- The record is read up to 8 MiB (`MAX_RECORD_BYTES`, "far above 200 entries").

### Inside `resolve_within`

Before the library is called, in this order: `TooLarge`; `NotText` (a NUL byte where Git looks
for one, `read::diff::is_binary`, or not UTF-8); `Generated` by name or by `@generated` or
`DO NOT EDIT` in the first five lines of a version; `Declined` (an ending in
`weave_core::DECLINED_EXTENSIONS`) or `NoGrammar` (an ending not in `EXTENSIONS`); `MarkerLine`
on any input; `WhitespaceOnly`; `TooDeep` by the bracket and indentation count (`too_deep`, on
the calling thread); `OutOfTime` (the run's deadline or its cancel, asked through the `expired`
closure). Then, on the library's thread (below): the syntax tree's depth (`depth::refusal`:
`TooDeep`, or `TooSlow` when the three parses pass `PARSE_BUDGET`, or `OutOfTime` when `expired`
says yes while they run); `OutOfTime` asked again.

The library then runs `weave_core::entity_merge_fmt` with plain Git-style markers (length 7,
not enhanced) and `Host::default()`, a host that grants nothing: no line merge in a process, no
attribute reader. `validate_merge`, which reads files, is never called. When the library's
element merge stopped at its depth bound (`weave_core::merge_went_too_deep`), the file is
`TooDeep` whatever the library answered. Otherwise `judge` applies the rules that look at the
answer, in this order; the first that fails is the reason:

1. **Clean** (`NotClean`): no conflict, no warning, no fall-back to a line merge, and no audit
   row that is a conflict or a settling by the library's own rules that drops one side's text.
   The library's `SiblingCoChange` finding (a class, object or enum both sides changed at
   different members) is "advisory, never a warning" in the library's words: it does not leave
   the file, and its parents become the file's `check` list. A `RuleSettled` answer counts as
   clean only when every rule it names is in `KEEPS_BOTH` (`D0 agreement`, the three `D1` rules,
   the four `D3` union rules); the `D4` and `D6` rules keep one side's layout over the other's
   text.
2. **Both sides parse** (`DoesNotParse`). Checked after the merge so the rule stands alone: a
   side that does not parse leaves the file even when the merged text parses.
3. **No marker line in the output** (`MarkerLine`).
4. **Line endings** (`LineEndings`, `line_endings`): the output must use the line endings of the
   first of ours, theirs and base that has a line break; mixed endings there leave the file. A
   final newline ours lacks is taken off; one ours has and the output lacks is not added.
5. **The output parses** (`DoesNotParse`): a tree with no error node for code
   (`extract_entities_with_tree`, `has_error`; no tree at all counts as not parsing),
   `serde_json` for JSON, `toml::Table` for TOML.
6. **Enums and layouts** (`EnumOrLayout`, `enum_or_layout`): an enum both sides changed
   differently, or, when any version contains `#[repr(`, a struct, union, enum or class both
   sides changed differently.
7. **The same value** (`SameValue`, below).
8. **Every line kept** (`LinesLost`, `lines_kept`), last, since it trusts nothing the library
   said.

After `judge`, `resolve_within` asks the deadline again: a merge that ended past it is
`OutOfTime`. A panic anywhere in the library or the judge is `Panicked`.

The numbering in the comments of `pure.rs` differs from this order: the module comment numbers
the guards differently (rule 8 the same value, rule 9 the line count), and `LeftReason`'s
comments call the line count "Rule 8".

### The marker scan

`has_marker_line` reads a marker line as the conflict editor does (`hasMarkerLine` in
`src/features/conflicts/blocks.ts`): a run of seven or more of one of `<`, `|`, `=`, `>` at the
start of a line, alone or followed by a space or a tab, holding no line break (one closing `\r`
allowed). Lines are split on `\r\n` when the text has one, otherwise on `\n`. Both readings are
pinned to one sample file, `crates/core/tests/fixtures/auto_resolve/marker_samples.json`, read by
`marker_lines_read_as_the_conflict_editor_reads_them` (Rust) and `markerSamples.test.ts`
(TypeScript). Why: a file that holds a marker-like line before the merge would be written with
one the editor then reads as a conflict, or the merge's own markers could pass as text.

### The line count

`lines_kept`: for every distinct line, the result must hold it `ours + theirs - base` times; when
both sides made the same change to its count, it may hold it once or twice that change. A line
is compared with trailing whitespace and one trailing `,` taken off; leading whitespace is kept,
since indentation is meaning in Python. Blank lines are not counted: "a merge may lay out the
space between what it joins differently, and a blank line carries no meaning". A side's change
dropped, a re-indent dropped, text invented or doubled all fail it.

What it cannot see: the order of lines, and where a line sits; blank lines; trailing whitespace;
one trailing comma.

### The same-value rule

`same_value`: in the result, a line ours added and a line theirs added under the same parent
(the nearest line above with less indentation) that assign the same literal value to different
names leave the file. Lines at the top of a file have no parent and are not looked at.
`literal_member` reads `name = value`, `name: value` and `name: Type = value`, after a comment
outside quotes (`#`, `//`, `/*`) and one trailing `,` or `;` are taken off. `reduce_value`
compares an integer by its number (an optional `-`, `_` separators, `0x`, `0o`, `0b` or decimal;
a multi-digit literal starting with `0` stays text), a quoted string by its contents whatever the
quote, and anything else by its text with whitespace collapsed. After a lone `:` only a number
or a string counts, since the text may be a type (a struct field, an interface member).

Its limits, both ways:

- It leaves some correct merges: any value after `=` counts, so two Python enum members `=
  auto()`, two attributes both `= None` under one `__init__`, or `const a = {` and `const b = {`
  in one function leave the file; so do two fields both defaulting to `0`.
- It misses some equal values: `2.0` against `2`, `1 << 1` against `2`, Rust suffixes (`2u8`), a
  triple-quoted or escaped-quote string against a plain one, and a TypeScript private field
  (`#a = 2`), whose whole line reads as a comment. Rust and TypeScript enums are covered by the
  enum rule whatever their spelling.

### The thread and its stack

`on_own_thread` runs the depth guard, the library and every parse of the sides and the result on
one scoped thread per file, named `perseus-auto-resolve`, with a `STACK_BYTES` (96 MiB) stack,
inside `catch_unwind`. A panic is `Panicked`; a thread that cannot start is `NoThread`. The
library starts no thread of its own: the fragments it cuts out and re-parses are parsed on this
thread too. The run itself calls `resolve_within` through `tokio::task::spawn_blocking`, so the
async runtime's threads never parse; the blocking pool's own stack (2 MiB) runs only the checks
that do not recurse. A stack overflow cannot be caught, which is why depth is bounded (below).
The stack is reserved, not committed: a file that nests little touches little of it.

### The depth guard

A stack overflow cannot be caught, so every recursion that file content can drive must be
bounded. What bounds each one:

| Recursion (reachable from `entity_merge_fmt` or the parses `resolve_within` makes) | Driven by | Bound | Stack per level: debug / `cargo test --release` |
| --- | --- | --- | --- |
| `weave-core`'s element merge, `merge_node` ↔ `merge_collection` (`elements.rs`; Go, JavaScript, TypeScript, Python) | every tree level where both sides changed something below, in a version's tree or in a fragment the library cut out and re-parsed | its own counter, `MAX_MERGE_DEPTH` = 1,024 (vendored change five) | arrays 14,166 / 2,654; objects 8,842 / 1,790; chains 3,469 / 927 (bytes per counted level, the whole stack at the cap over 1,024) |
| `elements.rs` `terminates` (a JavaScript `case`'s last statement block) | nested `{ … }` blocks | the bracket count, `MAX_DEPTH` = 256, counted over the whole text, strings and comments included | one small frame (not measured) |
| `elements.rs` `label` | a Go `literal_element` | one step (the element's value is never another `literal_element`) | — |
| `toml`'s parser (rule 4) and `toml_edit` (the library) | arrays, inline tables, dotted keys | 80 levels, its own `RecursionCheck`; the `unbounded` feature is off | 13,443 to 20,164 bytes (debug) |
| `serde_json` (rule 4, the library's data union) | arrays, objects | 128 levels, its own limit | under 26 bytes |
| weave `datafile.rs` values | data nesting | its own `MAX_DEPTH` = 256 | — |
| weave `dataunion.rs` `merge3`, `agrees` | a parsed JSON or TOML value | the parsers' 128 and 80 | — |
| weave `statement.rs` `statement_merge_inner` | nested statement blocks | its own `MAX_DEPTH` = 3 | — |
| tree-sitter (C) | — | iterative: its parse and cursor stacks are on the heap; it recurses only over zero-width nodes | — |
| sem-core's entity walk (`visit_node`), structural hash and the walks GitPerseus uses | — | iterative worklists | — |

Not reachable from what GitPerseus calls (by reading the call paths): sem-core's dataflow lowering
(`dataflow/lower.rs`: `stmt`, `places`, `val`), reached only through `EntityGraph::build`, which
only `validate_merge` calls, and GitPerseus never calls it; its call graphs (`parser/calls/*`),
`scope_resolve.rs`, `graph.rs` and topology; the OCaml binding walk (OCaml is not compiled in);
and the `oxc` fast path (not compiled). The recursion scan of both vendored crates
(`weave-core/src` whole, sem-core's extraction path) found no other cycle.

The guarantee is the counter: the element merge runs not only on the versions' trees but on
fragments it cuts out by line ranges (`container.rs`, `indentation_member_spans`; a member's
lines are merged through `elements::union`) and parses on their own, and a range that starts
inside a template literal, a `"""` or `'''` string, a Go raw string or a `/* */` comment parses as
code that the version's own tree holds as one token. Before the counter, such a file quit the app:
a hidden `+a` chain of 40,000 levels (80 KB) in a debug build, `!` × 307,000 at the size cap in a
release one. With it, the merge stops at 1,024 levels, the region stays a conflict, and
`merge_went_too_deep` tells `pure::merge` to leave the file as `TooDeep`.

`depth.rs` is the early, cheap refusal for depth a version shows. It parses each version with the
library's own function and grammar and walks the tree with a cursor (no stack per level); a
version deeper than `MAX_TREE_DEPTH`, which is `weave_core::MAX_MERGE_DEPTH`, is `TooDeep` before
the library runs. It cannot see depth hidden in a string or a comment, and does not need to.
The parses are bounded in time: `PARSE_BUDGET` (2 s) for the three, through tree-sitter's
progress callback (`sem_core`'s `parse_tree_until`, vendored change six), which also asks the
run's deadline and cancel; past the budget the file is `TooSlow`, past the deadline or on a
cancel `OutOfTime` (and a cancelled run answers the file `NotTried::Cancelled`).

JSON and TOML are not walked: `serde_json` refuses more than 128 levels (the `unbounded_depth`
feature, which `cargo_metadata` turns on in the app's build, only adds `disable_recursion_limit`,
and only `cargo_metadata` calls that, on its own deserializer at build time; no resolver path
calls it), `toml`'s parser refuses more than 80 levels of arrays, inline tables or dotted key
parts, and `MAX_DEPTH` leaves deeper brackets first anyway.

The arithmetic (`depth.rs` at `MAX_TREE_DEPTH`): every bounded recursion runs on the resolver's
thread, 96 MiB. The element merge held at its cap needs at most 14,166 KiB ≈ 13.9 MiB in a debug
build (nested arrays, the worst level; `resolve::depth::tests::measure_counted` bisects the stack
on which the library alone runs to its end at 2,000 levels), a safety factor of 6.9, and
2,654 KiB with `cargo test --release`; `toml`'s parser at most 80 × 20,164 bytes = 1.6 MiB. Nothing recurses over the merged output: the judge parses it and
walks it iteratively. The cap is 2.8 times the deepest real file found among 23,496
(lightningcss's `ast.d.ts`, a union of some 360 types, 361 levels; every other file is within
220).

Not proven: the frames of the app's own release build (fat LTO, one codegen unit) were not
measured, and nothing was measured on Windows.

What the guard costs, with `cargo test --release` (`resolve::depth::tests::guard_cost`, best of
3, ours and theirs each inserting a comment line): on 100 of this repository's own files, a
median of 1.2 ms against a whole resolve of 8.5 ms (0.28 s of 1.8 s in all, 16 %); on nine real
files of 213 to 294 KB, 19 to 98 ms against resolves of 130 to 610 ms. A debug build takes about
four times as long (82 to 395 ms on the large files).

The tests, in the default run: `depth_tests.rs`, `every_family_past_the_cap_is_left_as_too_deep`
(every construct in every compiled-in language, and JSON and TOML);
`the_named_deep_inputs_are_left_as_too_deep`; `the_librarys_counter_stops_one_level_past_the_cap`
(the library alone, in this process: the first level count its counter stops is within a few
levels of the cap, and one level less resolves);
`a_version_exactly_at_the_cap_resolves_on_the_resolvers_thread` (1,024 levels resolve, 1,025 are
left); `the_librarys_bound_is_the_tree_cap`; `a_slow_parse_is_stopped_by_the_budget_and_by_the_run`;
`nested_comments_are_not_a_deep_tree_and_do_not_overflow`. `depth_hidden_tests.rs`, each input in a
child process: a sweep of every deep family of every compiled-in grammar hidden in each of its
string and comment forms (128 inputs at 5,000 levels; a broken counter turns them `Resolved`), and
one hidden `!` chain at the size cap in a TypeScript template literal, which overflowed the stack
before the counter. On a real repository:
`a_file_that_nests_too_deep_is_left_and_the_others_are_resolved` (`auto_resolve_write.rs`).
`a_bracket_free_operator_chain_at_the_size_cap_fits_the_stack` (`pure.rs`) runs a chain that only
one side's function holds, which the element merge does not descend.

Marked `#[ignore]`, run with `cargo test -p perseus-core --lib resolve:: -- --ignored` after any
change to the vendored crates or to `resolve/` (a few minutes in a debug build):
`a_bracket_free_chain_is_stopped_by_the_librarys_counter` (the library alone overflows 1 MiB on a
chain at the size cap, in a child process, and on the production stack its counter leaves the
file); a hidden `+a` chain of 80,000 levels in every ending the element merge takes and each of its
string and comment forms; and `!` (`-` in Python) and `+a` at the size cap in every such ending.
The measurements run only with `PERSEUS_DEPTH_MEASURE=1`.

### Why `panic = "unwind"` stays

The root `Cargo.toml` keeps `panic = "unwind"` in `[profile.release]`, and its comment lists
automatic conflict resolution among the code that catches a library's panic with
`catch_unwind`. With `"abort"`, a panic in the library would end the app instead of leaving one
file as `Panicked`.

### The write

`write` in `ops.rs`, in the run's turn, for a resolved file:

1. The entry (path, the three stage blob ids, the hash of the text, `kept`, `check`) is added to
   the record.
2. `store::save_original` writes the working file's bytes as the run read them, then
   `store::persist` writes the record. Each goes through `write_new`: a new randomly named file
   beside the target, created only if nothing has that name (a symbolic link
   included), synced to the disk, then renamed over the target. So the saved bytes and the record
   are on the disk before the working file is replaced.
3. `save_file_as(repo, path, text, Some(start), sync: true, person: true)`: the same safe write
   as a save from the conflict editor. It checks the path, opens the file without following a
   link, refuses a read-only file as it refuses a person's save, writes only while the file still
   holds `start`, and replaces it with a synced new file renamed over it, keeping its permissions,
   extended attributes and ACL.
4. On any failure the entry and its saved bytes go again (the store with the last entry) and the
   file is as it was: `NotTried::Changed` when the file changed meanwhile (`FileChanged`),
   `NotTried::ReadOnly` when its mode bits make it read-only (`read_only`), `Failed` otherwise. A
   file that an ACL or its owner keeps from being written is refused by `save_file_as` and is
   `Failed`, with the sentence of a refused save. A failure to save the bytes or
   the record is `Could not keep the content of "PATH" from before it was resolved automatically,
   so it was not written.`

## The record of a run

`store.rs` keeps, under the git directory, `perseus/auto-resolve/`. While nothing is at that
name, it uses `memegit/auto-resolve/` instead when that is a folder and not a link (`OLD_DIR`: the
folder of the app before its rename, memegit up to 0.2.5), so a stop memegit resolved automatically
can still be accepted or put back after the update; its record is read as untrusted as the new
one's, and the old folder goes with its stop as the new one does.

- `<hash of the path>.orig`: the bytes each written file held before (`original_path`). The name
  comes from a hash of the path (Git's blob id of the path's bytes), never from the record.
- `record.json`: `Record { stop, files: [Entry] }`.
  - `stop`: `stop_id`, a hash of the operation in progress, HEAD's commit, Git's record of how far
    it is (`rebase-merge/done`, `rebase-apply/next`, `sequencer/todo`, `CHERRY_PICK_HEAD`,
    `REVERT_HEAD`, through `conflict_ops::stop_identity`) and `MERGE_HEAD`.
  - each `Entry`: `path`; `stages`, the base, ours and theirs blob ids of the conflict it was
    written for; `written`, the hash of the bytes written; `kept`; `check`.

The record is untrusted input:

- A record that cannot be opened without following a link, is not a regular file, is over
  8 MiB, or does not parse is an empty one; so is a record of another stop (`load`).
- An entry that does not parse is dropped, not the whole record (`readable_entries`), and is gone
  from the next record written.
- An entry is used only while the index's three stage ids are the ones it was written for and the
  working file's hash is `written` (`current`), and only while its path is conflicted. An entry
  of another conflict is never used; a run or a put back removes it, while the read and accept
  skip it. An entry of a path no longer conflicted (accepted, or marked resolved) is skipped by
  the read, refused by accept (`NotConflicted`) and put back, and never reached by a run, which
  tries conflicted paths only.
- A path in it is acted on only when it is, byte for byte, a conflicted path the core has just
  listed (the callers check).

When it is forgotten:

- one entry and its saved bytes: after a put back, and when a run finds the entry stale.
  Marking a file resolved (`mark_resolved_in`, which both accept and `conflict_mark_resolved`
  call) and taking a side (`conflict_take`) forget nothing: the entry stays until the stop is
  tidied, so the undo of the mark or the take leaves the state before it (see [Undo](#undo));
- the whole folder: with the last entry; at the end of a run whose record is empty; and through
  `tidy`, when no operation is in progress or the record belongs to another stop. `tidy` runs at
  the start of each run, in `op_continue`, `op_skip` and `op_abort` after Git's continue, skip or
  abort has run (not when the command is refused before Git runs), and in the step wrapper
  (`run_step` in `steps/wrap.rs`) after every other step, the staging kinds of `stage_family`
  aside (they change neither the operation nor its stop): a commit that concludes a merge,
  cherry-pick or revert, a reset, an undo, and any step after an operation ended outside the
  app. With no folder, `tidy` is one look at the disk (`exists`). Until it runs, a record of
  another stop reads as empty (`load`) and is never used.

Folder writes are not watched: the file watcher reports nothing for paths under `perseus/` in
the git directory (`classify_git` in `watch.rs`).

## The read

`conflict_auto_resolved(id)` calls `resolve::ops::auto_resolved` on the blocking pool. It returns
the files resolved automatically and not accepted: recorded for this conflict, still conflicted,
and still holding the bytes written. It writes and removes nothing. When the folder does not
exist, or no operation is in progress, it answers an empty list without reading the record.
An entry that cannot be checked is left out without failing the others.

The interface reads it (`readAutoResolved`) when the banner's line mounts (a tab switch mounts it
again), when the conflicted paths change, on every `RepoChanged` of the repository, and after each
of the feature's writes. Reads are numbered: an older answer never replaces a newer one. When a
read fails, the list is cleared (a list not known is never acted on) and the line says `The list
of files resolved automatically could not be read.` with **Read again**. The list goes when the
banner's line unmounts.

## Accept

`conflict_auto_accept(id, paths, op_id)` runs `RepoWriter::auto_accept(paths)`. Each path is its
own `MarkResolved` step, the step `conflict_mark_resolved` files. Inside that step's turn,
`written_state` checks, in order:

1. `check_relative` on the path (a refusal lands in `failed`);
2. the index's stages: none left is `NotConflicted`;
3. the record's entry: none is `Changed`;
4. `current`: the stage ids are the entry's and the working file hashes to `written`; otherwise
   `Changed`.

Only a file that passes all four reaches `mark_resolved_in`. It refuses a path inside a folder
that is a symbolic link or a file (`beyond_link`); that is reached only if the folder changes after
`written_state`, which cannot read the file there and answers `Changed`. Then it runs
`git update-index --add --remove -- <path>`. The entry and its saved bytes stay until the
stop ends. The answer, `AutoAccept`, puts each path in one group: `accepted`, `changed` (changed since, recorded for another conflict, or never
resolved automatically), `not_conflicted`, or `failed` (`AcceptFailed { path, message }`). A
failure for one path stops nothing.

The interface calls it for one file (**Accept**, with a question only over unsaved edits) or for
**Accept all**, which always asks and sends only the files whose `check` list is empty.
`notAcceptedWords` gives each group not accepted its own sentence.

Between the hash check and `git update-index`, which reads the file again from the disk, another
program's save to the file is what Git stages: the check and the stage are two reads of the
file.

## Undo

A run is not a step; the way back from a run is the saved bytes. Each accept is a `MarkResolved`
step, one of the kinds that stay undoable while an operation is stopped (`stage_family` in
`steps/wrap.rs`; [undo.md](undo.md)). Its undo puts the staging area back: the path is
conflicted again with the same stage ids, holding the resolved text. Since the accept kept the
record entry and the saved bytes, the file is listed again as resolved automatically and not
accepted, and accept and put back go through all their checks as before the accept. The undo
command reports the working tree, the index and the references changed (`undo_run`), and the
interface reads the list on that `RepoChanged`.

A file marked resolved with `conflict_mark_resolved` after the person edited it keeps its entry
too. After the undo of that mark, the working file does not hash to `written`: the read leaves
it out, accept answers `changed`, put back answers `PutBack::Changed` without
`even_if_changed`, and a new run removes the entry and tries the file, which then no longer
holds Git's merge (`ChangedAfterConflict`).

`conflict_take` keeps the entry too. The undo of a take (`TakeOurs`, `TakeTheirs` in
`steps/files.rs` `plan`) writes back the working file's bytes from before the take and puts the
index back with its conflict: a file that held the run's text is listed again, with accept and
put back; a file the person edited after the run does not hash to `written` and is treated as
above.

`conflict_auto_put_back(id, path, even_if_changed, op_id)` runs `RepoWriter::auto_put_back` in
one write turn, on the blocking pool (`put_back`):

1. `check_relative`;
2. no entry for the path, or the path not conflicted: refused, `"PATH" was not resolved
   automatically, so there is no conflict to put back.`;
3. an entry of another conflict: forgotten, and refused with the same sentence;
4. no saved bytes: `"PATH" cannot be put back: its content from before it was resolved
   automatically was not found.`;
5. the working file no longer hashes to `written` and `even_if_changed` is false: answers
   `PutBack::Changed`, with nothing changed;
6. otherwise the saved bytes are written with `save_file_as` (synced, and only while the file
   holds what was just read; when the working file could not be read, over 8 MiB for one, and
   `even_if_changed` is true, there is no such check), the entry is forgotten, and the answer is
   `PutBack::Done`.

The interface asks before putting back over unsaved edits, and asks again on `Changed` before
sending `even_if_changed: true`.

## Cancelling

`conflict_auto_resolve`, `conflict_auto_accept` and `conflict_auto_put_back` take an `opId`.

- A cancel while the command waits for the write turn fails it as `Cancelled`.
- A cancel during a run ends it as cancelled, found once like `GitTooOld` (a `cancelled` flag
  in `run`). The run sees the turn's token (`WriteTurn::cancel`) in three places: at the top of
  each loop turn, before any check of the next file; in a Git command of `try_file`, which
  returns `ErrorKind::Cancelled` once the token has fired (`runner.rs`); and in `try_file` just
  before `write`, after the merge. The file it is on then is `NotTried::Cancelled`, nothing is
  written for it, and it does not count against the file limit; every file after it is
  `NotTried::Cancelled` without being looked at. A file whose checks end with no Git command
  (by name, by `candidate`) while the cancel comes keeps its own reason; the next file is
  cancelled.
- The run still answers `Ok(AutoResolveRun)`: the files resolved before the cancel were
  written and recorded, and are reported. A run was cancelled exactly when a file is
  `NotTried::Cancelled`; then the log line reads
  `Resolved N of M conflicted files automatically before the run was cancelled; none is
  accepted yet.` A cancel after the last file's write leaves no file cancelled, and the run is
  answered and logged as one that finished.
- The interface (`takeRun`) tells a cancelled run as `Automatic resolution was cancelled.`,
  followed, when files were resolved, by the banner's count sentence (`resolvedCount`), never as
  `Automatic resolution failed for …`; files that failed before the cancel are in that notice's
  details (an error notice then, an information notice otherwise). Each cancelled file is listed
  with `Cancelled before this file was resolved.` After a cancelled run, the banner offers
  **Resolve automatically** again, also while files it resolved are listed (`AutoBanner`:
  `(ranHere === null && n === 0) || ranHere?.cancelled`), and does not say that none could be
  resolved. A new run answers those files `NotTried::AlreadyResolved` while they still hold what
  was written, and tries the others.
- During an accept, each later path's turn or `git update-index` is cancelled and lands in
  `failed`.

## The setting

`Settings::auto_resolve_conflicts` (`src-tauri/src/settings.rs`), on by default and read through
`false_or_true`: only a saved `false` turns it off, so a settings file written before the field
existed reads as on. `settings_set_auto_resolve_conflicts(on)` saves it
(`AppState::set_auto_resolve_conflicts`); `settings_get` returns it. No command takes it: the
interface reads it at each stop. See [../reference/settings.md](../reference/settings.md).

## The interface

- `autoState.ts` is on the first screen. It keeps the list per repository (`useAutoResolved`),
  sets the stop listener, and loads `autoResolve.tsx` on first need (`loadAuto`). A failed load is
  told once, `The conflict tools could not be loaded.`, and the next need loads again
  (`LazyAutoBanner`, `LazyAutoPanel`).
- The banner's line (`AutoBanner`) is mounted by `ConflictBanner` only while an operation is in
  progress with conflicted files. A run counts there only at its own stop of its own operation
  (`stopNumber`, `operationNumber` in `drafts.ts`).
- After each of the feature's writes, when the pressed control is gone, focus goes to the line's
  first enabled button, else to the banner's Continue when enabled (`[data-stop-next]`), else to
  the first conflicted row (`[data-conflict-row]`) (`keepFocus`).
- Names from the file (paths, the names in `kept` and `check`) reach the screen only through
  `oneLine`. The kinds and sides are the app's own (`KeptKind`, `KeptSide`), worded by the
  interface; no text of the library reaches the screen.

## The vendored library

| Crate | Version | Licence (manifest) |
| --- | --- | --- |
| `weave-core` | 0.7.0 | MIT OR Apache-2.0 |
| `sem-core` | 0.29.0 | MIT OR Apache-2.0 |

Both are copied whole under `vendor/` at the versions on crates.io and used through
`[patch.crates-io]` in the root `Cargo.toml`. `crates/core/Cargo.toml` asks for `weave-core =
"=0.7.0"` and for `sem-core = "=0.29.0"` with no default features and `grammar-core` (for the
parse check and the cache clear). Why vendored: so that four changes can be made
(`vendor/README.md`). Each is marked in the source with a comment starting `perseus:`
(`grep -rn "perseus:" vendor/`):

1. **Core grammars only.** `vendor/weave-core/Cargo.toml` asks `sem-core` for `grammar-core`
   (TypeScript, TSX, JavaScript, Python, Go, Rust, Java and the built-in data formats) in place of
   `["git", "parallel", "grammar-all", "mmap"]`, which link 36 grammars plus libgit2, rayon and
   memmap2. `vendor/sem-core/Cargo.toml` gets a `[lints.rust]` table allowing `dead_code` and
   `unused_imports`, which that subset would otherwise warn about.
2. **A fixed parse cache.** `vendor/sem-core/src/parser/cache.rs` `config()` returns a constant:
   in memory only, capped at 32 MiB (`PERSEUS_CAPACITY_BYTES`), no disk folder. The published
   version read `SEM_PARSE_CACHE*`, `XDG_CACHE_HOME` and `HOME`, and could write to a folder on
   disk.
3. **No debug environment reads.** `WEAVE_DEBUG_ELEMENTS` in `vendor/weave-core/src/elements.rs`
   and `SEM_FASTPATH` in `vendor/sem-core/src/parser/fast_extractor.rs` are removed.
4. **No on-disk facts store.** `ciborium` is optional in `vendor/sem-core/Cargo.toml`, behind a
   `facts-store` feature GitPerseus does not turn on; `parser/facts_store.rs` gets a stand-in whose
   loads miss and saves fail. Its crates are Apache-2.0 only.

The copies carry `LICENSE-MIT` and `LICENSE-APACHE`, written in the repository (the published
packages ship none); GitPerseus uses the crates under MIT. The crates they bring into `Cargo.lock`
are listed with their licences in `THIRD-PARTY-NOTICES.md`. Both texts of each copy, and those of
every crate they bring that ships in the app, are in `src-tauri/resources/THIRD-PARTY-NOTICES.txt`,
which `bundle.resources` in `tauri.conf.json` puts in the app bundle's `Contents/Resources/`.

The root `Cargo.toml` comment above `[patch.crates-io]` names all four changes, the facts store
among them.

How to update the crates: [../develop/building.md](../develop/building.md#vendored-crates-and-patches).

## Tests

- **`pure.rs` unit tests** (`cargo test -p perseus-core --lib resolve`): each rule on answers made
  by hand, the `KEEPS_BOTH` rules, the advisory's `check`, the kinds, and the stack test.
  `ops.rs` has unit tests for the marker cut, the `check-attr` reading and `same_frame`.
- **`crates/core/tests/it/auto_resolve.rs`**: the pure function on every fixture case. Each case
  is a folder under `crates/core/tests/fixtures/auto_resolve/<case>/` with five files: `base`,
  `ours`, `theirs`, `weave` (the library's own answer) and `path` (the file's path, which picks
  the grammar). `RESOLVED` lists the cases written with the library's answer byte for byte;
  `LEFT` lists the others with their reason. `the_table_of_every_case` prints every case's
  outcome (`--nocapture`). Of the 49 cases, 20 are resolved (the 19 in `RESOLVED` and
  `f_no_final_newline`, which has its own test).
- **`auto_resolve_guards.rs`**: the same-value rule, generated files, depth, YAML, the advisory.
- **`auto_resolve_git.rs`**: real stops; every question to Git; and
  `gits_own_merge_matches_the_working_file_of_every_trial_case`, which puts every fixture case in
  one repository and stops it by a merge, a rebase and a cherry-pick in each conflict style
  (unset, `diff3`, `zdiff3`).
- **`auto_resolve_write.rs`** and **`auto_resolve_accept.rs`**: the run's writes, the record,
  accept, put back, clean-up, the limits, and the undo of an accept or a mark resolved.
- **`crates/core/tests/auto_resolve_cache.rs`** is a test program of its own: the library's parse
  cache is one per process, and it checks that a run leaves it empty, which another test running
  in parallel in the `it` program could fill meanwhile.
- **Interface**: `autoResolve.test.tsx`, `markerSamples.test.ts`, and the integration test in
  `conflicts.test.tsx`.

Add a case: a new folder with the five files, then its name in `RESOLVED` or `LEFT`. The table
test and the Git match test read every folder. See
[../develop/adding-a-language.md](../develop/adding-a-language.md).

### The test hooks

Under `#[cfg(any(test, feature = "test-support"))]`:

- `pure::hooks`: `library_calls` (how many times this thread called the library), `panic_on`
  (a path whose merge panics), `cache_entries` (the parse cache's size);
- `ops::hooks`: `set_limits` (other file and time limits for one repository), `set_old_git`
  (adds `--perseus-test-unknown-option` to `merge-file`, which every Git answers with the usage
  exit).

`test-support` is turned on only in `[dev-dependencies]`: by `crates/core` on itself, and by
`src-tauri/Cargo.toml` and `crates/askpass/Cargo.toml`. So test builds, and bench builds of the
core, have the hooks. With the workspace's `resolver = "3"`, a dev-dependency's features do not
reach a normal build, so a release build of the app holds none of these hooks.

## The bench

`crates/core/benches/auto_resolve.rs` times `resolve::resolve` (guards included) on a
TypeScript file of 200 lines and one of 3,000, ours adding a function at the end and theirs
changing one in the middle. The first call of the process is timed alone (it builds the
registry and the parsers). Each size is then the median of 21 calls after 2 warm-ups, with the
parse cache emptied before each call, as a run empties it.

```sh
cargo bench -p perseus-core --bench auto_resolve -- --gate
```

With `--gate` it exits non-zero unless the 200-line median is under 20 ms and the 3,000-line
median under 150 ms.

## Known limits

- **One tab notices an outside end.** An operation is seen to end only by the mounted banner
  (`followOp` feeds `operationSeen`), and only the active tab's `Workspace` is mounted. When an
  operation of another tab is ended outside the app and a new one of the same kind stops before
  the tab is shown again, the old run still counts there: **Resolve automatically** is hidden,
  and the line shows nothing or `None of the conflicted files could be resolved automatically.`
  The same happens when the end and the new stop fall between two status reads.
- **Whole-run reasons per file.** `AttributesConflicted` and `GitTooOld` are repeated for each
  file in the list of files left.
- **Focus after the last accept.** When the last file is accepted and Continue becomes enabled,
  `keepFocus` can put focus on Continue, which for a merge continues without a question.
- **The same-value rule** leaves some correct merges and misses some equal values (above).
- **The line count** cannot see order, blank lines, trailing whitespace or one trailing comma
  (above).
- **An empty blob.** For a file added on both sides, `git hash-object -w --stdin` writes the
  empty blob into the object store.
- **Accept's window.** A save by another program between `written_state` and `git update-index`
  is what Git stages.
- **`NotClean` has several causes** (a conflict, a warning, a line merge, a settling that drops a
  side); the interface says one sentence for all of them.
- **The soft time limit**: a file already in the library when 5 s pass runs to its end. The
  guard's parses stop at their budget, the deadline or a cancel, but the library's own merge is
  not stopped: a file that parses fast and merges slowly holds the run past its limit (a one-line
  array of 38,000 elements in a test file took 6.5 s in a release build). The library's own
  parses are not budgeted either, so a file whose guard parses finish just under the 2 s budget
  can take about three times that in all (5.8 s seen in a release build).

# Adding a language to automatic resolution

Automatic conflict resolution tries a file only when its name ends in an extension it knows. This
page says where those extensions live, what a new one needs, which cases to add and what to run.
How the feature works is on [../architecture/auto-resolve.md](../architecture/auto-resolve.md).

## Where the languages are decided

Three lists decide whether a file is tried:

- **`EXTENSIONS`** in `crates/core/src/resolve/pure.rs`: each extension tried, with the check
  that the merged result parses (`Lang`):
  - `Lang::Code`: a tree-sitter grammar the library carries; the result's tree must have no error
    node (`parses`, through the parser registry `REGISTRY`);
  - `Lang::Json`: `serde_json`;
  - `Lang::Toml`: `toml::Table`.

  A name must be longer than the extension (a file named `.ts` is not tried). An extension not in
  the list leaves the file as `NoGrammar`.
- **`weave_core::DECLINED_EXTENSIONS`** in the vendored library: extensions the library itself
  merges line by line (`.hs`, `.vue`, `.erb`, `.svelte` and its forms today). These are checked
  first and leave the file as `Declined`, whatever `EXTENSIONS` says.
- **The grammars compiled in.** `vendor/weave-core/Cargo.toml` asks `sem-core` for
  `grammar-core` only (TypeScript, TSX, JavaScript, Python, Go, Rust, Java), the first change in
  `vendor/README.md`. `vendor/sem-core/Cargo.toml` lists a `lang-*` feature per grammar
  (`lang-c`, `lang-swift`, `lang-ruby`, …), each turning on one `tree-sitter-*` crate.

For a code language, the extension must be in `EXTENSIONS` as `Lang::Code` and its grammar
must be compiled in. With the extension listed and no grammar, nothing can show that a result
parses (`parses` counts no tree as not parsing), so every file of that kind is left.

## What a new language needs

1. **The grammar.** Add its `lang-*` feature to the `features` list of `[dependencies.sem-core]`
   in `vendor/weave-core/Cargo.toml`, beside `grammar-core`, and keep the `perseus:` comment
   there true. A data format with a parser already in the build may need no grammar; give it a
   `Lang` value of its own and a branch in `parses`.
2. **The lock file.** The grammar crate, and what it brings, are new packages in `Cargo.lock`.
   Cargo needs the network to fetch them once. Every build runs with `--locked` for the askpass
   helper ([building.md](building.md#the-askpass-helper-is-built-first)), so the lock must be
   updated and committed with the change.
3. **The notices.** Run `npm run notices` and commit the regenerated
   `src-tauri/resources/THIRD-PARTY-NOTICES.txt` (`npm run check` fails until you do). Add each new
   package to the table in `THIRD-PARTY-NOTICES.md` too, with the licence its manifest declares.
   Read each licence first: change 4 in `vendor/README.md` removed crates that are Apache-2.0
   only.
4. **The extension.** Add each extension to `EXTENSIONS` in `pure.rs`, and update its comment.
5. **The rules that read lines.** Check that each rule after the merge reads the new language
   right:
   - `literal_member` and `without_comment` (the same-value rule) know `name = value`,
     `name: value` and `name: Type = value`, and comments that start with `#`, `//` or `/*`.
     A language whose comments start otherwise (`--`, `;`) reads its comments as values.
   - `enum_or_layout` treats a file as having a fixed layout when a version contains `#[repr(`.
     A language with another way to fix a layout needs its own mark there.
   - `too_deep` counts `(`, `[` and `{` and leading whitespace.
   - `generated` knows lock and generated files by name (`GENERATED_NAMES`,
     `GENERATED_ENDINGS`) and by `@generated` or `DO NOT EDIT` in the first five lines. Add the
     new language's lock and generated files.
6. **The kinds.** `kind_of` in `pure.rs` maps the library's entity type names to the app's
   `KeptKind` by the words they contain (`function`, `class`, `struct`, …); an unknown name is
   `Item`. If the new grammar's entity types use other words, add them. The interface words each
   kind in `KIND` (`src/features/conflicts/autoResolve.tsx`); a new `KeptKind` needs a word there
   and in the generated bindings.
7. **The pages.** Add the language to the table of languages in
   [../user/auto-resolve.md](../user/auto-resolve.md), and to the help sentence under
   **Resolve conflicts automatically** in `src/features/settings/GeneralSection.tsx` if its words
   change.

## Cases to add

Each case is a folder under `crates/core/tests/fixtures/auto_resolve/<case>/` with five files:

| File | What it holds |
| --- | --- |
| `base` | the common ancestor |
| `ours` | the current side |
| `theirs` | the incoming side |
| `weave` | the library's own answer for these three, byte for byte |
| `path` | the file's path in the repository; its extension picks the grammar |

No tool writes `weave`: it is the library's answer, so produce it by calling the library on the
three versions and saving what it returns, then read it.

The folder's own `.gitattributes` (`* -text`) keeps every byte as written, CRLF included. A test
fixture elsewhere that must keep CRLF needs a folder with such a file: the root `.gitattributes`
(`* text=auto eol=lf`) turns CRLF into LF when a file is committed.

Add the case's name to one of the lists in `crates/core/tests/it/auto_resolve.rs`:

- `RESOLVED`: the cases every guard accepts. The test checks that the answer is written as
  `weave`, byte for byte.
- `LEFT`: each case with the `LeftReason` it is left for.

`the_table_of_every_case` runs every folder and prints its outcome
(`cargo test -p perseus-core --test it the_table_of_every_case -- --nocapture`). It does not fail
for a case missing from both lists, so add the name by hand.
`gits_own_merge_matches_the_working_file_of_every_trial_case` in `auto_resolve_git.rs` puts every
folder in one repository (at `cases/<case>/<path>`), stops it by a merge, a rebase and a
cherry-pick in each conflict style, and checks that Git's own merge of the stages equals what Git
wrote.

For a new language, add at least:

- two sides that each add a different function, method or class;
- two sides that change different parts of one function;
- both sides changing one function differently (left, `NotClean`);
- a side that does not parse (left, `DoesNotParse`);
- for a language with enums or fixed layouts, both sides changing one (left, `EnumOrLayout`);
- for a language where two members may take the same value, both sides adding one under one
  parent (left, `SameValue`).

## What to run

From the repository root:

```sh
cargo test -p perseus-core --lib resolve
cargo test -p perseus-core --test it auto_resolve
cargo test -p perseus-core --test auto_resolve_cache
cargo bench -p perseus-core --bench auto_resolve -- --gate
```

- `--lib resolve`: the unit tests of the rules in `pure.rs` and `ops.rs`.
- `--test it auto_resolve`: the fixture cases, the guards, the Git checks, the writes and
  accept (the `auto_resolve*` modules of `crates/core/tests/it/`).
- `--test auto_resolve_cache`: that a run leaves the library's parse cache empty.
- The bench gate: a TypeScript file of 200 lines under 20 ms and one of 3,000 lines under
  150 ms. It does not time the new language; a larger grammar shows in the first call's time,
  which the bench prints.

`npm run check` runs the tests with the rest (`cargo test --workspace`), not the bench gate
([checks.md](checks.md)). The marker samples are shared with the interface: when a change
touches the marker scan, `markerSamples.test.ts` must pass too.

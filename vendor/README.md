# Vendored crates

GitPerseus resolves conflicted files again, by function, class and key, with
`weave-core` and the `sem-core` parser it is built on. Both are copied here at
exactly the versions published on crates.io and used through
`[patch.crates-io]` in the workspace manifest, so that six changes can be made
to them. Besides those, the copies differ from the published packages only in
the license files added here (below) and the `.cargo-ok` marker removed.

| crate | version | license (manifest) | source |
|---|---|---|---|
| `weave-core` | 0.7.0 | MIT OR Apache-2.0 | crates.io, `https://github.com/Ataraxy-Labs/weave` |
| `sem-core` | 0.29.0 | MIT OR Apache-2.0 | crates.io, `https://github.com/Ataraxy-Labs/sem` |

The published packages ship no license file. Each copy here carries
`LICENSE-MIT` and `LICENSE-APACHE`, the two licenses the manifests declare,
written here: the standard texts, with a copyright line naming "the <crate>
authors" and the repository, since the packages name no holder. They are not
the upstream repositories' own files (fetching those needs the network).
GitPerseus uses the crates under MIT.

Every change is marked in the source with a comment that starts `perseus:`.
`grep -rn "perseus:" vendor/` lists them.

## The six changes

1. **weave-core asks sem-core for the core grammars only.**
   - Where: `vendor/weave-core/Cargo.toml`, `[dependencies.sem-core]`.
   - What: `features = ["grammar-core"]` (with `default-features = false`, as
     published) instead of `["git", "parallel", "grammar-all", "mmap"]`.
   - Why: the published set links 36 grammars (about 83 MB in the app) plus
     libgit2, rayon and memmap2, none of which the merge needs. `grammar-core` is
     TypeScript, TSX, JavaScript, Python, Go, Rust and Java, plus sem-core's
     built-in data formats (JSON, TOML, YAML and others); about 10 MB.
   - With that subset, sem-core's tables for the other languages are never
     used, so `vendor/sem-core/Cargo.toml` also gets a `[lints.rust]` table
     allowing `dead_code` and `unused_imports` (otherwise every build prints 17
     warnings). The sources are not edited for this.
   - Adding a language later: add its feature (`lang-c`, `lang-swift`, ...) to
     this list.

2. **sem-core's parse cache has a fixed setting and reads no environment.**
   - Where: `vendor/sem-core/src/parser/cache.rs`, `config()` (and the
     now-unused `DEFAULT_CAPACITY_BYTES`, marked `allow(dead_code)`).
   - What: `config()` returns a constant: cache on, in memory only, capped at
     32 MiB (`PERSEUS_CAPACITY_BYTES`), `disk_dir: None`. The published version
     read `SEM_PARSE_CACHE`, `SEM_PARSE_CACHE_BYTES`, `SEM_PARSE_CACHE_DISK`,
     `SEM_PARSE_CACHE_DIR`, `XDG_CACHE_HOME` and `HOME`, and with
     `SEM_PARSE_CACHE_DISK` set wrote entity lists to a directory on disk.
   - Why: no library in GitPerseus reads the environment or writes a file the
     person did not ask for. GitPerseus clears the cache
     (`sem_core::parser::cache::clear()`) after every run.

3. **The two debug environment reads are removed.**
   - Where: `vendor/weave-core/src/elements.rs`, `why()` (`WEAVE_DEBUG_ELEMENTS`,
     which printed refusals to stderr), and
     `vendor/sem-core/src/parser/fast_extractor.rs`, `enabled_flag()`
     (`SEM_FASTPATH`; the fast path is not compiled, so it stays off).
   - Why: as for change 2.

4. **sem-core's on-disk facts store is not compiled with its CBOR crates.**
   - Where: `vendor/sem-core/Cargo.toml` (`ciborium` made `optional`, behind a
     new feature `facts-store`, which GitPerseus does not turn on) and
     `vendor/sem-core/src/parser/facts_store.rs` (a small `mod ciborium` used
     when the feature is off: every load is a clean miss, every save fails).
   - Why: `ciborium`, `ciborium-io` and `ciborium-ll` are Apache-2.0 only, and
     the owner asked for MIT. Only the facts store, which the merge never
     reaches, uses them; `half`, `zerocopy`, `zerocopy-derive` and `crunchy`
     leave the build with them.
   - sem-core's own tests in `incremental.rs` and `scope_resolve.rs` use
     `ciborium` directly; they need `--features facts-store`.

5. **weave-core's element merge counts its depth and stops at 1,024.**
   - Where: `vendor/weave-core/src/elements.rs` (`MAX_MERGE_DEPTH`,
     `merge_went_too_deep`, the `depth` field of `M`, and `merge_node`, a new
     function around the published one, renamed `merge_node_within`) and
     `vendor/weave-core/src/lib.rs` (one `pub use` of the two).
   - What: `merge_node` counts the calls open; past `MAX_MERGE_DEPTH` (1,024) it
     refuses (`None`) the way the element merge already refuses what it cannot
     merge, so the region stays a conflict, and sets a flag on the thread that
     `merge_went_too_deep()` reads and clears. `merge_collection` reaches
     `merge_node` again for each element it descends into, so its levels are
     counted too. GitPerseus leaves such a file as "nests too deeply"; its own
     `MAX_TREE_DEPTH` is this constant.
   - Why: the element merge recursed once per tree level with no bound, and
     not only over the versions' trees: it re-parses line ranges on their own,
     and a range that starts inside a string or a comment re-parses as code as
     deep as the text is long. A stack overflow quits the app. No check outside
     the library can see every range it cuts.

6. **sem-core has a parse its caller can stop.**
   - Where: `vendor/sem-core/src/parser/plugins/code/mod.rs`,
     `parse_tree_until` (new, after `parse_tree`).
   - What: `parse_tree` with tree-sitter's progress callback, asking a closure
     as the parse goes; `None` once it says stop (the parser is then reset).
     The read is the one `tree_sitter::Parser::parse` uses.
   - Why: GitPerseus's depth guard parses each version before the library runs,
     and a version written to drive the parser's error recovery takes seconds.
     The guard stops at its budget, the run's time limit or a cancel. GitPerseus
     does not depend on `tree-sitter` itself, so the call lives here.

`serde_yaml` (and with it `ryu`, Apache-2.0 OR BSL-1.0) stays: sem-core
(`plugins/yaml.rs`, `system/config.rs`, `system/contracts.rs`,
`system/lockfiles.rs`) and weave-core (`datafile.rs`, `dataunion.rs`) use it,
and cutting it out of both is not a small change. GitPerseus itself no longer
tries YAML files.

## Redoing the changes on a new version

1. Copy the new packages from `~/.cargo/registry/src/*/weave-core-<v>` and
   `.../sem-core-<v>` over these directories (keep the license files and this
   README), and update the versions in `crates/core/Cargo.toml`
   (`weave-core = "=<v>"`, and `sem-core`'s `version`). The workspace's
   `[patch.crates-io]` names only the two paths, so it needs no change.
2. Redo change 1 in the new `weave-core/Cargo.toml`, and change 4 in the new
   `sem-core/Cargo.toml` and `facts_store.rs`. Redo changes 5 and 6, and look
   for any new recursion the merge reaches (`docs/architecture/auto-resolve.md`,
   "The depth guard", lists those known).
3. Redo changes 2 and 3 where the same reads now live, then search both copies:
   `grep -rn "env::var\|var_os" vendor/weave-core/src vendor/sem-core/src`.
   Every hit left must be in a test, or in a module that `entity_merge_fmt`
   does not reach (sem-core's graph, session, differ, dataflow, system, index,
   persist and git modules today). Check by following weave-core's
   `use sem_core::` items.
4. Run the resolver's tests: `cargo test -p perseus-core --test it auto_resolve`
   (the `auto_resolve*` modules of `crates/core/tests/it/`) and
   `cargo test -p perseus-core --test auto_resolve_cache`.
5. Run the resolver's slow tests too, which the default run skips:
   `cargo test -p perseus-core --lib resolve:: -- --ignored` (a few minutes in a
   debug build: depth hidden in strings and comments in every ending, at the size
   cap, and the library's counter on the production stack). Run them after any
   change to the vendored crates or to `crates/core/src/resolve/`.

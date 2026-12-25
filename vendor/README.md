# Vendored crates

memegit resolves conflicted files again, by function, class and key, with
`weave-core` and the `sem-core` parser it is built on. Both are copied here at
exactly the versions published on crates.io and used through
`[patch.crates-io]` in the workspace manifest, so that three changes can be made
to them. Nothing else in these copies differs from the published packages.

| crate | version | license (manifest) | source |
|---|---|---|---|
| `weave-core` | 0.7.0 | MIT OR Apache-2.0 | crates.io, `https://github.com/Ataraxy-Labs/weave` |
| `sem-core` | 0.29.0 | MIT OR Apache-2.0 | crates.io, `https://github.com/Ataraxy-Labs/sem` |

The published packages ship no license file. Each copy here carries
`LICENSE-MIT` (the standard MIT text with a copyright line naming the
project's authors and repository) and `LICENSE-APACHE` (the standard
Apache-2.0 text), the two licenses the manifests declare. memegit uses them
under MIT.

Every change is marked in the source with a comment that starts `memegit:`.
`grep -rn "memegit:" vendor/` lists them.

## The three changes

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
     32 MiB (`MEMEGIT_CAPACITY_BYTES`), `disk_dir: None`. The published version
     read `SEM_PARSE_CACHE`, `SEM_PARSE_CACHE_BYTES`, `SEM_PARSE_CACHE_DISK`,
     `SEM_PARSE_CACHE_DIR`, `XDG_CACHE_HOME` and `HOME`, and with
     `SEM_PARSE_CACHE_DISK` set wrote entity lists to a directory on disk.
   - Why: no library in memegit reads the environment or writes a file the
     person did not ask for. memegit clears the cache
     (`sem_core::parser::cache::clear()`) after every run.

3. **The two debug environment reads are removed.**
   - Where: `vendor/weave-core/src/elements.rs`, `why()` (`WEAVE_DEBUG_ELEMENTS`,
     which printed refusals to stderr), and
     `vendor/sem-core/src/parser/fast_extractor.rs`, `enabled_flag()`
     (`SEM_FASTPATH`; the fast path is not compiled, so it stays off).
   - Why: as for change 2.

## Redoing the changes on a new version

1. Copy the new packages from `~/.cargo/registry/src/*/weave-core-<v>` and
   `.../sem-core-<v>` over these directories (keep the license files and this
   README), and update the versions in the workspace's `[patch.crates-io]` and
   in `crates/core/Cargo.toml` (`weave-core = "=<v>"`).
2. Redo change 1 in the new `weave-core/Cargo.toml`.
3. Redo changes 2 and 3 where the same reads now live, then search both copies:
   `grep -rn "env::var\|var_os" vendor/weave-core/src vendor/sem-core/src`.
   Every hit left must be in a test, or in a module that `entity_merge_fmt`
   does not reach (sem-core's graph, session, differ, dataflow, system, index,
   persist and git modules today). Check by following weave-core's
   `use sem_core::` items.
4. Run the resolver's tests: `cargo test -p memegit-core --test auto_resolve`.

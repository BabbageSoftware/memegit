# Developing memegit

These pages are for a developer who builds, tests, measures or changes memegit. They say which
commands to run, what each one checks, and the rules a change must keep. Commands are given as
`package.json`, the scripts or the code's own comments write them. How the app is built inside,
layer by layer, is in [../architecture/index.md](../architecture/index.md); these pages link there
and do not repeat it.

## Pages

- [building.md](building.md): what a build needs, the commands that build and run the app, the
  build profiles, the dependencies, and what the app needs at run time.
- [checks.md](checks.md): `npm run check` step by step, the interface tests, the Rust tests, the
  generated bindings and the bundle size check.
- [benchmarks-and-gates.md](benchmarks-and-gates.md): the core's bench programs and their gates,
  and the scripts that measure the built app (launch, memory, scrolling, staging).
- [fixtures.md](fixtures.md): the benchmark repositories `npm run fixtures` writes.
- [conventions.md](conventions.md): layers, naming, errors, comments, the security and speed rules
  a change must keep, tests first, commit messages.
- [adding-a-command.md](adding-a-command.md): one read and one write followed through every layer,
  and a checklist for a new command.
- [adding-a-language.md](adding-a-language.md): where automatic conflict resolution's languages
  are decided, what a new one needs, the cases to add and what to run.

## Map of the repository

The top level of the checkout:

| Path | What is in it |
| --- | --- |
| `src/` | The interface: React 19 and TypeScript. `main.tsx`, `Root.tsx`, `App.tsx`, `features/` (one folder per subject), `ipc/` (the generated `bindings.ts`, `errors.ts`, `events.ts`), `measure/` (the interface's half of measurement mode), `styles/`, `test/` (shared test stand-ins). Test files sit beside the code they test. |
| `src-tauri/` | The app crate `memegit` (Tauri 2): `src/` (commands, state, events, settings, measurement mode), `build.rs` (builds the askpass helper first), `tauri.conf.json`, `capabilities/` (what the window may do), `icons/`. |
| `crates/core/` | The library `memegit-core`, all Git logic: `src/`, `tests/` (integration tests), `benches/` (speed gates), `examples/` (`watch_memory.rs`). |
| `crates/askpass/` | `memegit-askpass`, the helper Git and SSH run to ask the app for a password; `src/main.rs` and `tests/`. |
| `vendor/` | `weave-core` and `sem-core`, the two crates automatic conflict resolution uses, copied and patched; `README.md` says what was changed and how to redo it ([building.md](building.md#vendored-crates-and-patches)). |
| `crates/fixtures/` | `memegit-fixtures`, the tool that writes the benchmark repositories; `src/main.rs` and `tests/generate.rs`. |
| `scripts/` | `check.sh` (`npm run check`), `check-bundle.sh`, the four `measure-*.sh` scripts, `lib/proc.sh` (process helpers they share), and the Vitest tests of the scripts. |
| `public/` | Files served as they are: `theme-boot.js`. |
| `docs/` | This documentation: `user/`, `architecture/`, `develop/`, `reference/`, the manual smoke checklists in `smoke/`, and planning notes. |
| `index.html` | The page the web view loads: it runs `/theme-boot.js`, then `/src/main.tsx`. |
| `package.json`, `package-lock.json` | The npm scripts and the interface's dependencies, pinned to exact versions. |
| `Cargo.toml`, `Cargo.lock` | The Rust workspace (members `src-tauri` and `crates/*`), its shared dependencies and its build profiles. |
| `rust-toolchain.toml` | The Rust toolchain the workspace builds with. |
| `tsconfig.json` | TypeScript settings; it covers `src`, `scripts` and `vite.config.ts`. |
| `vite.config.ts` | The Vite build and dev server, and the Vitest projects. |
| `README.md` | The project's overview for a first reader: what the app does, its speed limits, how to build it. |
| `CONTRIBUTING.md` | How to send a change: the check to run, the rules a review holds it to, what a bug report needs. |
| `LICENSE` | The MIT licence memegit is released under. |
| `THIRD-PARTY-NOTICES.md` | The packages automatic conflict resolution added to `Cargo.lock`, the two vendored crates among them, with their licences. |

Not in the repository (`.gitignore`): `node_modules/`, `dist/` (what `vite build` writes),
`target/` (cargo's output, and the fixtures under `target/fixtures/`), `src-tauri/gen/` and
`src-tauri/binaries/` (where `build.rs` copies the askpass helper).

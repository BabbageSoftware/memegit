# Building and running

GitPerseus builds for macOS and nowhere else. `crates/core/src/platform/mod.rs` stops a build for
any other target with `compile_error!`: "GitPerseus builds only for macOS." The message goes on to
name what another target would need in `src/platform`.

## What a build needs

### The Xcode Command Line Tools

The Rust build compiles C code (`aws-lc-sys`, `ring` and the tree-sitter grammars of automatic
conflict resolution, through the `cc` crate) and links with Apple's tools. Install
them with `xcode-select --install`, or install Xcode.

### Rust

`rust-toolchain.toml` pins the toolchain:

| Key | Value |
| --- | --- |
| `channel` | `1.100.1` |
| `profile` | `minimal` |
| `components` | `clippy`, `rustfmt` |

With rustup, the first `cargo` command in the checkout installs that toolchain.

The workspace (root `Cargo.toml`) uses `resolver = "3"` and `edition = "2024"`. Its members are
`src-tauri` and `crates/*`. Every crate has `version = "0.2.5"`, `license = "MIT"` and
`publish = false`. The licence text is `LICENSE` at the repository root.

The shared dependencies, as `[workspace.dependencies]` in the root `Cargo.toml` pins them (it also
names `perseus-core` by path, `crates/core`, for the crates that use it):

| Crate | Version | Features |
| --- | --- | --- |
| `gix` | `0.91.0` | no default features; `sha1`, `parallel` (the core adds `blob-diff`, `status`, `revision`) |
| `serde` | `1.0.230` | `derive` |
| `serde_json` | `1.0.157` | |
| `specta` | `=2.0.0-rc.29` | `derive` |
| `tempfile` | `3.27.0` | |
| `thiserror` | `2.0.21` | |
| `tokio` | `1.55.0` | `io-util`, `macros`, `process`, `sync`, `time` |
| `notify` | `9.0.1` | no default features; `macos_fsevent` |

The app crate (`src-tauri/Cargo.toml`) adds `tauri` `2.13.1`, `tauri-plugin-dialog` `2.9.0`,
`tauri-specta` `=2.0.0-rc.30` (features `derive`, `typescript`), `specta-typescript` `0.0.16`,
and the build dependency `tauri-build` `2.8.1`. The core (`crates/core/Cargo.toml`) adds
`unicode-normalization` `0.1.26`, `portable-pty` `0.9.0`, `ureq` `3.6.0` (no default features;
`rustls`), `weave-core` `=0.7.0` and `sem-core` `=0.29.0` (the latter with no default features;
`grammar-core`) for automatic conflict resolution, both vendored (see
[Vendored crates and patches](#vendored-crates-and-patches)), `toml` `0.8.23`, `libc` `0.2.192`
on Unix, and `security-framework` `3.7.0` on macOS. The comment on
`ureq` says why it is set up so: "a blocking HTTPS client on rustls (aws-lc-rs, webpki roots), no
async runtime of its own; without gzip, which GitHub's small JSON answers do not need." The askpass
helper has no dependencies: "Started by Git and SSH many times: standard library only"
(`crates/askpass/Cargo.toml`). The fixtures tool has none either (`crates/fixtures/Cargo.toml`).

`Cargo.lock` (format `version = 4`) holds 555 packages: the four workspace crates, the two
vendored crates (`weave-core` and `sem-core`, path packages under `vendor/`) and 549 from
crates.io. No package comes from a git source.

### Node.js and npm

`package.json` pins every dependency to one exact version.

| Package | Version |
| --- | --- |
| `react`, `react-dom` | `19.3.1` |
| `@tauri-apps/api` | `2.13.0` |
| `@codemirror/state` | `6.7.6` |
| `@codemirror/view` | `6.44.3` |
| `@codemirror/commands` | `6.11.2` |
| `@xterm/xterm` | `6.0.0` |
| `@xterm/addon-fit` | `0.11.0` |
| `@tauri-apps/cli` (dev) | `2.13.1` |
| `vite` (dev) | `8.4.5` |
| `@vitejs/plugin-react` (dev) | `6.3.1` |
| `tailwindcss`, `@tailwindcss/vite` (dev) | `4.3.5` |
| `typescript` (dev) | `7.1.2` |
| `vitest` (dev) | `5.1.2` |
| `jsdom` (dev) | `31.3.0` |
| `@testing-library/react` (dev) | `16.3.3` |
| `@testing-library/dom` (dev) | `10.4.2` |
| `@testing-library/user-event` (dev) | `14.6.15` |
| `@types/node` (dev) | `24.19.5` |
| `@types/react` (dev) | `19.3.4` |
| `@types/react-dom` (dev) | `19.3.0` |

`package.json` names no Node.js version (it has no `engines` field). The packages in
`package-lock.json` (`lockfileVersion: 3`) state their own: `jsdom` needs
`^22.22.2 || ^24.15.0 || >=26.0.0`, `vitest` `^22.12.0 || ^24.0.0 || >=26.0.0`, and `vite`
`^20.19.0 || >=22.12.0`. A Node.js that meets `jsdom`'s range meets the other two.

Install the interface's dependencies from the lock file:

```sh
npm ci
```

### Git

The app, the tests, the benches and the fixtures tool run `git`. The app needs Git 2.35 or newer,
and automatic conflict resolution Git 2.43 or newer (see "What the app needs at run time" below).

## The commands

The npm scripts, as `package.json` defines them:

| Command | Definition | What it does |
| --- | --- | --- |
| `npm run dev` | `vite` | Starts Vite's dev server for the interface alone. `vite.config.ts` fixes it at port 5173 (`strictPort: true`) and does not watch `src-tauri/` or `target/`. |
| `npm run build` | `vite build` | Builds the interface into `dist/`. It does not type check; `npm run check` runs `tsc --noEmit` separately. |
| `npm run tauri dev` | `tauri` with `dev` | The Tauri CLI. It runs `beforeDevCommand` (`npm run dev`) and opens the app on `devUrl` (`http://localhost:5173`), both from `src-tauri/tauri.conf.json`. |
| `npm run tauri build` | `tauri` with `build` | The Tauri CLI. It runs `beforeBuildCommand` (`npm run build`), builds the app from `frontendDist` (`../dist`) and bundles it. |
| `npm run notices` | `node scripts/third-party-notices.mjs` | Writes `src-tauri/resources/THIRD-PARTY-NOTICES.txt`, the third-party packages that ship with their licence texts (see [checks.md](checks.md), "The third-party notices"). Run it, and commit the result, whenever a dependency changes. |

`tauri.conf.json` sets the bundle: `targets` is `["app"]`, `minimumSystemVersion` is `13.3`,
`externalBin` is `["binaries/perseus-askpass"]`, and `resources` maps
`resources/THIRD-PARTY-NOTICES.txt` and `../LICENSE` (paths from `src-tauri/`) to
`THIRD-PARTY-NOTICES.txt` and `LICENSE`. The result lands at
`target/release/bundle/macos/GitPerseus.app`, with `perseus-askpass` beside the executable in
`GitPerseus.app/Contents/MacOS/`, and the two text files in `GitPerseus.app/Contents/Resources/`.
The app's build script (`tauri_build`) also copies them next to the binary in the cargo target
folder (`target/debug/`, for example), and a build fails when one of them is missing. It is not signed or notarised: `tauri.conf.json` names no signing
identity. The measurement scripts run the binary at `target/release/perseus`, which they say
`npm run tauri build` makes.

### The askpass helper is built first

`src-tauri/build.rs` builds `perseus-askpass` before `tauri_build` runs, because
`bundle.externalBin` needs the helper at `binaries/perseus-askpass-<target triple>`. It runs:

```sh
cargo build --release --locked -p perseus-askpass --target <target> --target-dir <OUT_DIR>/askpass
```

It builds in a target folder of its own because the outer build holds the lock on the usual one,
and it removes `RUSTC_WORKSPACE_WRAPPER` from the inner build: "Clippy and coverage wrappers are for
the outer build only".
It copies the result into `src-tauri/binaries/` only when the bytes changed, so the build script
does not make itself run again. Because of `--locked`, this step fails when `Cargo.lock` is not
up to date with the manifests.

## Build profiles

The root `Cargo.toml` sets two profiles. Its comments give the reasons.

### `[profile.release]`

```toml
[profile.release]
lto = "fat"
codegen-units = 1
panic = "unwind"
strip = "symbols"
```

- `lto = "fat"` and `codegen-units = 1`: "for a smaller and faster binary". The comment gives the
  cost: a clean build of `-p perseus` measured at 143 s against 56 s with cargo's defaults.
- `cargo bench` builds with this profile too: "the bench profile inherits it".
- `panic = "unwind"` is cargo's default, written down "so nobody changes it". The app catches a
  library's panic on purpose with `catch_unwind` (the comment names the references read, the pull
  requests, the graph store, the steps engine, the platform layer and automatic conflict
  resolution). `"abort"` would turn each
  of those into a crash.
- `strip = "symbols"`: the symbols are stripped, 4,745,696 bytes of a 34,453,648-byte binary
  (measured). A panic's message with its file and line stays. A backtrace shows addresses only.
  The unwind tables are not touched, so `catch_unwind` catches as before.

### `[profile.dev]`

```toml
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = false
```

These apply to dev and test builds. The workspace's own crates get line tables only, "so a panic's
backtrace still names file and line". Dependencies get no debug info. The comment gives the trade:
"Less to write and link on every build; a debugger shows no variables."

### Other build settings in the manifests

- `src-tauri/Cargo.toml`: the library has `doctest = false` ("rustdoc would build and run an empty
  harness per `cargo test`"). The binary `perseus` has `test = false`: "a test harness for it would
  be a full link of the app".
- `crates/core/Cargo.toml`: the library has `bench = false` (its test harness does not take
  `--gate`) and `doctest = false` ("No doc tests exist"). "A doc test added later needs this
  removed."
- `crates/askpass/Cargo.toml` and `crates/fixtures/Cargo.toml`: each binary has `test = false`;
  the tests in their `tests/` folders still build it.

## Vendored crates and patches

Two crates are copied into `vendor/` and patched: `weave-core` 0.7.0, the syntax-aware three-way
merge automatic conflict resolution uses, and `sem-core` 0.29.0, the parser it is built on. Both
are the crates.io releases of those versions, with four changes, each marked in the source with a
comment that starts `perseus:` (`grep -rn "perseus:" vendor/`). `vendor/README.md` says what each
change is and why; [../architecture/auto-resolve.md](../architecture/auto-resolve.md#the-vendored-library)
sums them up.

How they are wired in:

- The root `Cargo.toml` has a `[patch.crates-io]` section that points `weave-core` and `sem-core`
  at `vendor/weave-core` and `vendor/sem-core`. Its comment names the four changes,
  the fourth being the facts store (change 4 in `vendor/README.md`).
- `crates/core/Cargo.toml` asks for `weave-core = "=0.7.0"` and
  `sem-core = { version = "=0.29.0", default-features = false, features = ["grammar-core"] }`.
  The exact versions keep the patch matching the copies.
- The copies are path dependencies outside the workspace members, so the workspace's lints and
  `cargo fmt` do not apply to them. `vendor/sem-core/Cargo.toml` has its own `[lints.rust]` table.
- Every other package outside the workspace, the crates the two copies depend on included, is the
  crates.io release `Cargo.lock` names. A build needs no network for the two copies; it needs the
  crates.io registry for the rest.
- The copies carry `LICENSE-MIT` and `LICENSE-APACHE`. GitPerseus uses them under MIT. Both
  texts of each copy, and those of the crates they bring, are in
  `src-tauri/resources/THIRD-PARTY-NOTICES.txt`, which the app bundle carries.

To move to a new version, follow "Redoing the changes on a new version" in `vendor/README.md`.
Its last step runs the resolver's tests, which are modules of the `it` program and one program
of their own:

```sh
cargo test -p perseus-core --test it auto_resolve
cargo test -p perseus-core --test auto_resolve_cache
```

To add a language, see [adding-a-language.md](adding-a-language.md).

## What the app needs at run time

### macOS

macOS 13.3 or newer (`minimumSystemVersion` in `src-tauri/tauri.conf.json`).

### Git

The app runs Git for every write, so it needs a `git` program of version 2.35 or newer
(`MIN_GIT = (2, 35, 0)` in `crates/core/src/platform/mod.rs`). Automatic conflict resolution runs
`git merge-file --object-id --diff-algorithm=histogram`; the code's comment says a Git older than
2.43 does not know those options. Such a Git answers with its usage exit (129): from the first
file that reaches that command, each file is left as it is, with `Automatic resolution needs Git
2.43 or newer.` No version number is read for this.

`run` in `src-tauri/src/lib.rs` looks for it on a thread of its own while the window is made,
with `platform::locate_git`:

1. The places to look come from `git_candidates` (`crates/core/src/platform/macos.rs`): `git` in
   each folder of `PATH`, in order, then `/opt/homebrew/bin/git`, `/usr/local/bin/git` and
   `/usr/bin/git`. A relative path and a repeated path are dropped. The comment says why the
   fixed places are there: "an app started from the Dock inherits only a minimal `PATH`".
2. A candidate that is not executable is skipped.
3. Each remaining candidate is run as `<path> --version` with `LC_MESSAGES=C`. One that does not
   run, fails, or prints no version is skipped.
4. The first one at 2.35 or newer is used.

When none is found, the error is `GitMissing`: "Git was not found. GitPerseus needs Git 2.35 or
newer." When every one found is older, it is `GitTooOld`: "GitPerseus needs Git 2.35 or newer; found
<a>.<b>.<c>." with the path of the first old one as detail. A lookup thread that panics counts as
Git not found (`git_found` in `lib.rs`). What the person sees then is described in
[../architecture/layers.md](../architecture/layers.md) ("How the app starts").

The environment each Git child gets, including the login shell's environment the app reads once,
is in [../architecture/writes.md](../architecture/writes.md).

### The askpass helper

`askpass_path` (`src-tauri/src/prompts.rs`) looks for `perseus-askpass` beside the running binary:
in the app bundle, or in the cargo target folder under `tauri dev`. A build with debug assertions
also looks up to five folders above, where cargo puts test binaries. It is "Never searched for on
`PATH`." Without it, Git cannot ask the app for a password, and GitPerseus says so at startup with a
warning that stays until dismissed ([../user/notifications.md](../user/notifications.md#cards)).

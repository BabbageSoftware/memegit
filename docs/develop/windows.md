# Building on Windows

Windows support is in progress. From v0.2.0 on, the release workflow
(`.github/workflows/release.yml`) builds and releases it for Windows; it is not built on this
project's Mac. This page is for the person who builds GitPerseus on a Windows
PC during the port: what to install, the one script to run, and the log file to send back.

The code for Windows is written on a Mac that has no Windows compiler. Each round goes like this:
pull `main` on the PC, run `scripts\windows\check.ps1`, send back `target\windows-check.log`.
The script does not stop at the first failing step, so one run reports as much as it can.

## What to install

| What | Version | Notes |
| --- | --- | --- |
| [Git for Windows](https://git-scm.com/download/win) | 2.35 or later | The app runs it, and so do the tests. Automatic conflict resolution needs 2.43 or later. In the installer, keep "Git from the command line and also from 3rd-party software", so `git` is on `PATH`. |
| [Rust through rustup](https://rustup.rs) | `1.100.1`, from `rust-toolchain.toml` | Take the default host, `x86_64-pc-windows-msvc`. `rustup-init` offers to install Visual Studio itself; installing the C++ Build Tools below first is enough. Then install the pinned toolchain once (below). |
| [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) | current | In the installer, choose the workload "Desktop development with C++". It brings the MSVC compiler and linker and a Windows SDK. The Rust build compiles C code (`aws-lc-sys`, `ring`, the tree-sitter grammars) and links with them. |
| [Node.js](https://nodejs.org/) | `^22.22.2`, `^24.15.0` or 26 or later | The range `jsdom` asks for ([building.md](building.md#nodejs-and-npm)). npm comes with it. |
| [WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) | Evergreen | Windows 11 has it. On Windows 10, install it if the script reports it missing. |

No NASM, CMake or Perl is needed: `aws-lc-rs` turns on `aws-lc-sys`'s `prebuilt-nasm` feature,
so on x64 Windows `aws-lc-sys` uses its prebuilt assembly objects when no `nasm` is found, and it
compiles the C code with the `cc` crate.

The script runs with `RUSTUP_AUTO_INSTALL=0`, so it does not download a missing toolchain. In the
checkout, install the pinned one once, with the two components the checks use:

```powershell
rustup toolchain install 1.100.1 --profile minimal --component clippy,rustfmt
```

Open a new PowerShell window after the installers, so its `PATH` has `git`, `cargo` and `node`.

Windows 10 version 1809 (build 17763) or later, x64, is the target. Administrator rights are not
needed for anything on this page except the installers above.

## Getting the code

Clone to a short path, such as `C:\src\perseus`. Cargo's build folders are deep, and Windows
limits a path to 260 characters unless long paths are on (the script reports
`LongPathsEnabled` and `core.longpaths`; it changes neither).

```powershell
git clone https://github.com/BabbageSoftware/perseus.git C:\src\perseus
cd C:\src\perseus
```

### Line endings

The Git for Windows installer sets `core.autocrlf=true`, which checks text files out with CRLF.
`.gitattributes` at the repository root says `* text=auto eol=lf`, so every text file is checked
out with LF whatever `core.autocrlf` says. That matters: tests compare generated files byte for
byte (`src/ipc/bindings.ts`, the third-party notices), the shell scripts run under bash, and the
fixtures hold exact bytes. `crates/core/tests/fixtures/auto_resolve/.gitattributes` turns all
conversion off for those fixtures. A new fixture that must keep CRLF goes in a folder with its own
`.gitattributes` saying `* -text`; anywhere else Git turns its CRLF into LF on commit.

A checkout made before `.gitattributes` existed keeps its CRLF files; the script's "line endings"
line says so. To check every file out again (this throws away uncommitted changes):

```powershell
git rm --cached -r -q .
git reset --hard
```

## Running the check

From the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\windows\check.ps1
```

`-ExecutionPolicy Bypass` applies to that one run; no setting changes. The script can be started
from any folder (give its full path). It is written for Windows PowerShell 5.1, the one Windows
includes. Run it only with that `-File` line: do not dot-source it (`. .\check.ps1`), which would
run it inside your own session.

After a pull that changed `package-lock.json`, add `-Install`, so `npm ci` brings `node_modules`
up to date.

| Switch | What it does |
| --- | --- |
| `-Install` | Runs `npm ci` even when `node_modules` exists. Without it, `npm ci` runs only when `node_modules` is missing. |
| `-SkipTests` | Leaves out the two `cargo test` steps. |
| `-Bundle` | Also runs `tauri build`, which builds the installer, and prints its path. |
| `-Only <step>` | Runs the prerequisites and that one step. |

The steps, in order. Each runs even when an earlier one failed. A step that cannot run at all
(cargo missing, `node_modules` missing) says `skipped: needs …`.

| Step | Runs |
| --- | --- |
| `prerequisites` | Reports Windows and the processor, Git, rustup, rustc, cargo, the Rust host and targets, clippy and rustfmt, the MSVC linker (through `vswhere`), the Windows SDK, Node and npm against the range above, the WebView2 Runtime, free disk space, long paths, `core.autocrlf` and the line endings of four files, `src-tauri\icons\icon.ico`, and NSIS. Never fails the run on its own. |
| `npm-ci` | `npm ci` |
| `check-askpass` | `cargo check --locked --keep-going -p perseus-askpass` |
| `check-core` | `cargo check --locked --keep-going -p perseus-core` |
| `check-app` | `cargo check --locked --keep-going -p perseus` |
| `check-all-targets` | `cargo check --locked --keep-going --workspace --all-targets` (the tests compile) |
| `clippy` | `cargo clippy --locked --keep-going --workspace --all-targets -- -D warnings` |
| `tsc` | `node node_modules\typescript\bin\tsc --noEmit` |
| `vitest` | `node node_modules\vitest\vitest.mjs run` |
| `vite-build` | `node node_modules\vite\bin\vite.js build` |
| `test-core` | `cargo test --locked --workspace --exclude perseus --no-fail-fast` |
| `test-app` | `cargo test --locked -p perseus --no-fail-fast` |
| `build-app` | `cargo build --locked -p perseus` |
| `bundle` | `node node_modules\@tauri-apps\cli\tauri.js build` (with `-Bundle` only) |

The tests are split in two so that the core's tests still run when the app crate does not build.
`test-core`, `test-app` and `build-app` print compiler messages in cargo's short form; the check
steps before them print any compiler error in full. The interface tools run through `node` with
the file that `node_modules\.bin`'s shims run.

While it runs, the script sets `CARGO_TERM_COLOR=never`, `NO_COLOR=1`, `RUST_BACKTRACE=1` and
`RUSTUP_AUTO_INSTALL=0`, and puts their old values back at the end. It writes to the log any
variable that changes a build: `CARGO_TARGET_DIR`, `CARGO_HOME`, `RUSTUP_HOME`,
`RUSTUP_TOOLCHAIN`, `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS`, `CARGO_BUILD_TARGET`,
`RUSTC_WRAPPER`, `CARGO_INCREMENTAL` and `NSIS_PATH`. With `CARGO_TARGET_DIR` set, the `bundle`
step looks for the installer there; a relative value is looked for from the repository root, then
from `src-tauri\` (where the Tauri CLI runs cargo), and the log names the folder used. The script contacts nothing itself; cargo and npm fetch from
crates.io and npm's registry. With `-Bundle`, `tauri build` also downloads NSIS and Tauri's NSIS
plugin (`nsis_tauri_utils`) from GitHub when it finds no NSIS through `NSIS_PATH` or `PATH`.

### What to send back

Everything goes to one file, `target\windows-check.log` (UTF-8). The console shows a line when
each step starts, with the clock time, and one when it ends, with its result and seconds. Then
comes a summary: each step's result and time, the cargo and vitest test counts, and the log's full
path. Send that file back. The log has the same clock times; to watch a long step, run
`Get-Content target\windows-check.log -Wait -Tail 20` in a second window. Ctrl+C stops the run;
the script then still writes the summary of the steps that ran, to the log first and then to the
console. The log holds everything up to the stop either way: each line is written to the file as
it comes.

Each run first renames the previous log to `target\windows-check.prev.log` (one generation). After
an `-Only` rerun, send both files. If the previous log cannot be renamed (a second run or an
editor still holding it), the run writes `target\windows-check.<date-time>.log` instead; the
console says so at the start, and the summary's `Log:` line always names the file actually
written. If no log can be opened at all (a read-only folder, say), the script says why, prints
everything on the console instead, and exits 2: send the console output.

The exit status is 0 when every step that ran passed and none was skipped for a missing tool, 1
otherwise, and 2 when the log could not be opened, the script was not run as a file, or `-Only`
named no step.

## Running the app

Once `check-app` passes:

```powershell
npm ci
npm run tauri dev
```

`npm run tauri build` (or the script's `-Bundle`) builds the installer, an `.exe` under
`target\release\bundle\nsis\`.

The `target\debug\perseus.exe` that `build-app` writes is a development build: it loads its
interface from `http://localhost:5173`, so started on its own it shows an error page. To run the
app, use `npm run tauri dev`, or install it with the installer from `-Bundle`.

### npm scripts on Windows

| Command | On Windows |
| --- | --- |
| `npm run tauri dev`, `npm run tauri build` | Need no bash: their hooks (`beforeDevCommand`, `beforeBuildCommand` in `src-tauri/tauri.conf.json`) are `npm run dev` and `npm run build`, plain commands. |
| `npm run bindings` | Needs no bash: it is `node scripts/bindings.mjs`, which sets `UPDATE_BINDINGS=1` itself. |
| `npm run notices` | Needs no bash: it is a Node script. |
| `npm run check` | Does not run: it is `scripts/check.sh`, a bash script, and stays the full check on macOS ([checks.md](checks.md)). On Windows, run `scripts\windows\check.ps1`. |
| `npm run fixtures`, the `measure-*.sh` scripts | Not for Windows: the benches and their gates are measured on macOS ([benchmarks-and-gates.md](benchmarks-and-gates.md)). |

## The installer

The Windows bundle settings are in `src-tauri/tauri.windows.conf.json`, which Tauri merges over
`src-tauri/tauri.conf.json` when it builds for Windows; macOS reads the shared file alone.

| Key | Value | What it means |
| --- | --- | --- |
| `bundle.targets` | `["nsis"]` | An NSIS installer, an `.exe`. |
| `bundle.windows.nsis.installMode` | `currentUser` | Installs for the current user, with no administrator prompt. |
| `bundle.windows.webviewInstallMode` | `downloadBootstrapper`, `silent` | Where the WebView2 Runtime is missing, the installer downloads Microsoft's bootstrapper and runs it. Where it is present, nothing is downloaded. |
| `bundle.icon` | `icons/icon.ico`, `icons/icon.png` | The `.ico` is the executable's and the installer's icon; `tauri-build` needs it for the Windows executable's resources. It was converted from `icon.png` by the Tauri CLI (`tauri icon`) and holds 16, 24, 32, 48, 64 and 256 pixel images. |

The shared file keeps the identifier `com.gitperseus.app`, the helper `perseus-askpass` in
`externalBin` (Tauri installs it beside `perseus.exe`, where the app looks for it), and the two files in
`resources`: `THIRD-PARTY-NOTICES.txt` and `LICENSE`. On MSVC the app's build script builds the
helper with the C runtime linked statically, as `tauri-build` does for the app, so neither needs
the Visual C++ Redistributable.

The installer is not signed. Windows SmartScreen shows "Windows protected your PC" when it is
started; choose "More info", then "Run anyway".

## The main thread's stack

The linker gives a Windows program's main thread 1 MiB of stack unless told otherwise; macOS
gives 8 MiB. Tauri runs a command's invoke handler, which builds the command's future, on the
thread that delivered the call. On Windows that is the main thread, because WebView2 raises the
`WebResourceRequested` event that carries the call on the thread that made the webview, and wry
calls Tauri's handler inside it (`wry` `src/webview2/mod.rs`). In 0.2.2 some of those
futures took frames of up to 1.4 MiB, and the app quit with a stack overflow (`code
0xC00000FD` in the stack probe).

Two things keep it from happening again. The operations' futures are boxed, and clippy's
`large_futures` keeps them small (see `docs/architecture/writes.md`). And
`src-tauri/build.rs` links the app's binary with an 8 MiB stack reserve when the target is
Windows: `/STACK:8388608` for MSVC, `-Wl,--stack,8388608` for the GNU toolchain. It decides
from `CARGO_CFG_TARGET_OS` and `CARGO_CFG_TARGET_ENV`, because the build script runs on the
host. The argument is passed with `cargo:rustc-link-arg-bins`, so it applies to `perseus.exe`
only: not to the library or its test programs, and not to `perseus-askpass`, which is another
package. Threads the app starts through Rust (`std::thread`, tokio) ask for their own size
(2 MiB) and keep it. Threads that native code creates with the default size (the thread pool,
COM, loader threads) also get 8 MiB of reserved address space; only what they use is committed,
so on x64 that costs nothing that matters. On macOS nothing changes.

`node scripts/check-windows-exe.mjs <path to perseus.exe>` checks a built exe without running
it. It fails unless the stack reserve is at least 8 MiB. It also finds the stack probe
(`__chkstk`) by its code bytes, lists the five largest frames the code asks it for, and fails
when one is over 256 KiB. When it cannot find the probe in a 64-bit x64 exe it fails too: the
probe's bytes have changed (a new MSVC), so update the pattern in the script; until then
`--allow-missing-probe` turns that failure into a notice for a local run. The release workflow
and `check.ps1` never pass it. For other files (32-bit) it prints a notice and checks the
reserve alone. `scripts/windows/check.ps1 -Bundle` runs it after the bundle step, and the
release workflow runs it on the release build (see `docs/develop/releasing.md`).

## When the app quits

When GitPerseus quits without being asked to, read the end of `crash.log` in the app's local data
folder: `%LOCALAPPDATA%\com.gitperseus.app\crash.log` on Windows, `~/Library/Application
Support/com.gitperseus.app/crash.log` on macOS. Each record starts with its UTC time and its kind:

| Kind | What it means |
| --- | --- |
| `start` | A run began: version, system, process id and, on Windows, the executable's module base. |
| `exit` | One line per step of a deliberate end, in order: `exit requested: the last window closed` or `exit requested by the app` (with its code, or `restart`), `window 'main' close requested`, `window 'main' destroyed`, `exit event`, `the updater ends the process to install`, `restart after installing an update`. |
| `panic` | A Rust panic. The record names the version, the system, the module base (Windows), the thread, the source line, the message and a backtrace. |
| `native crash` | Windows only: an exception nothing handled, such as an access violation (`code 0xC0000005`) in `unsafe` code or a stack overflow (`code 0xC00000FD`). Windows Error Reporting still runs afterwards. The line is described below. |
| `unclean end` | Written at the next start: the run named ended without a clean exit. |

How to read the tail of a run (from its `start` line on):

- `exit` lines: the app or the system asked it to close, and they say which way. A
  `window 'main' close requested` with no click of yours means something closed the window
  (Alt+F4, the page, Windows).
- A `panic` or `native crash` record: the app crashed there.
- Nothing after `start`, and an `unclean end` for that run at the next start: the process was
  ended from outside (Task Manager, an installer, a job that ended it) or by an abort that skips
  every handler (a fail-fast, an allocation failure).

The module base turns an address into an offset in `perseus.exe` (address minus base), which
names a function only with that build's symbol file; release builds do not keep one yet.

A `native crash` line, on one line:

    [2026-12-28T10:00:00.123Z] native crash: code 0xC00000FD at 0x00007FF7C47291C7, module base
    0x00007FF7C2BF0000, thread 95620, main thread, stack 0x000000E3C1A00000 to 0x000000E3C2200000,
    sp 0x000000E3C1A01FF0, returns +0xBA8213 +0x4F21A0 +0x1F00A

Up to `thread N` it is what 0.2.2 wrote. Then:

- `main thread` or `not the main thread`: whether the thread is the one that installed the
  filter at start (the main thread, which runs the window and Tauri's command handlers);
  `main thread unknown` when that id was not kept.
- `stack <lowest> to <highest>`: the thread's stack (`GetCurrentThreadStackLimits`), and `sp`:
  the stack pointer at the fault (the context's `Rsp`). `sp` minus the lowest address is the
  stack that was left. In an overflow from one large frame that can still be a lot: the frame
  asked for more than it, and the stack probe faulted well below `sp`, so the recorded `sp` can
  be far from the lowest address.
- `returns`: up to 16 return-address candidates, as offsets from the module base, nearest the
  stack pointer first. They are words read from the stack between `sp` and the stack's highest
  address (at most 64 KiB of it, never outside the thread's own stack) whose value falls inside
  `perseus.exe`. Most are return addresses, so they name the calls that led to the fault; a stale
  one or a pointer to the program's data can be among them. `returns none`: none was found;
  `returns not read`: the stack pointer, the bounds or the program's size were not known, or no
  part of the stack above `sp` was readable. Before reading, the filter asks Windows
  (`VirtualQuery`, at most 8 times) which regions there are committed and neither guard nor
  no-access pages, and reads only those, skipping unreadable ones upward. No other stack content
  is written, since it can hold passwords or tokens.

The filter allocates nothing and uses about 1.5 KiB of stack beyond what the system calls it
makes take. After a stack overflow only the stack the system keeps back for handlers is left.
That room is Rust's runtime's, not the filter's: the runtime asks for 20 KiB
(`SetThreadStackGuarantee`) on the main thread before `main` and on each thread it starts, for
its own "has overflowed its stack" message, which runs first and then lets this filter run.
The filter asks for none itself.

Each run keeps a marker, `session-<pid>.running`, beside the log while it runs; a second instance
has its own. A measurement run (`--measure`) writes no marker and no `start` or `exit` line. A run
adds a few short lines; over 256 KB at start the log becomes `crash.prev.log`.

What the file holds: no environment, command line or file content. A panic's message is put on
one line and capped, and passwords and tokens GitPerseus knows, and credentials in URLs, are removed
from it; it can still show a repository path or your user name. The file never leaves the
machine: nothing sends it anywhere, so attach it to a report yourself.

## Known limits

- **In progress.** Nothing on this page has been tried on Windows yet. Expect the first rounds to
  fail to compile.
- **Tests that assume Unix.** Many Rust tests run shell scripts, Unix paths or Unix process
  checks, and the Vitest tests of `scripts/check.sh` and the measure scripts run bash. They fail
  on Windows until they are ported; the log names them.
- **Unsigned installer.** SmartScreen warns, as above.
- **Cancel ends Git at once.** On Windows a cancel ends the Git process and its children
  immediately; Git cannot clean up, so a cancelled write may leave `.git\index.lock` behind.
  Remove it once no Git program is running in that repository.
- **`core.autocrlf`.** With `core.autocrlf=true` (Git for Windows' default), Git converts nearly
  every text file, and automatic conflict resolution leaves every file Git converts as it is, so
  on such a machine it resolves little.

//! Builds the askpass helper before `tauri_build` runs, because Tauri's
//! `bundle.externalBin` needs it at `binaries/memegit-askpass-<target triple>` both to
//! copy it beside the app's binary (development, tests) and to bundle it.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    build_askpass();
    main_thread_stack();
    tauri_build::build()
}

/// The stack the app's main thread is given on Windows: 8 MiB, what macOS gives it. The
/// linker's default there is 1 MiB, and Tauri runs a command's invoke handler, which
/// builds the command's future, on the thread that delivered the call: the main thread.
const MAIN_THREAD_STACK: u32 = 8 * 1024 * 1024;

/// Windows targets: links the app's binary (`memegit`, this package's only `[[bin]]`) with
/// a [`MAIN_THREAD_STACK`] stack reserve. `-bins` keeps it off the library, its tests and
/// the askpass helper (another package, built by [`build_askpass`]); threads the app starts
/// itself keep Rust's own size. Decided from the target cargo names, since this script
/// runs on the host. Nothing for any other target.
fn main_thread_stack() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if let Some(arg) = stack_link_arg(&os, &target_env) {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}

/// The linker argument that sets the main thread's stack reserve for target `os` with
/// toolchain `target_env`: MSVC's `link.exe` and GNU `ld` spell it differently. `None`
/// off Windows, and for a Windows toolchain neither of them (whose linker is unknown here).
fn stack_link_arg(os: &str, target_env: &str) -> Option<String> {
    match (os, target_env) {
        ("windows", "msvc") => Some(format!("/STACK:{MAIN_THREAD_STACK}")),
        ("windows", "gnu") => Some(format!("-Wl,--stack,{MAIN_THREAD_STACK}")),
        _ => None,
    }
}

/// Runs `cargo build --release -p memegit-askpass` for the target being built, in a
/// target folder of its own (the outer build holds the lock on the usual one), and
/// copies the result into `binaries/`, only when it changed so this script does not
/// make itself rerun.
fn build_askpass() {
    let manifest_dir = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let workspace = manifest_dir
        .parent()
        .expect("src-tauri is inside the workspace");
    let target = env("TARGET");
    let target_dir = PathBuf::from(env("OUT_DIR")).join("askpass");
    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("crates/askpass").display()
    );

    let mut cargo = Command::new(env("CARGO"));
    // MSVC (Windows): the helper links the C runtime statically, as `tauri-build` makes the
    // app do (`build > windows > staticVCRuntime`, on by default), so a Windows without the
    // Visual C++ Redistributable can still start it beside the app. Added to the flags cargo
    // gave this script, which the inner build otherwise inherits as they are.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let mut flags = std::env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
        if !flags.is_empty() {
            flags.push('\x1f');
        }
        flags.push_str("-Ctarget-feature=+crt-static");
        cargo.env("CARGO_ENCODED_RUSTFLAGS", flags);
    }
    let status = cargo
        .current_dir(workspace)
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "memegit-askpass",
            "--target",
        ])
        .arg(&target)
        .arg("--target-dir")
        .arg(&target_dir)
        // Clippy and coverage wrappers are for the outer build only.
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("run cargo to build memegit-askpass");
    assert!(status.success(), "building memegit-askpass failed");

    let exe = std::env::consts::EXE_SUFFIX;
    let built = target_dir
        .join(&target)
        .join("release")
        .join(format!("memegit-askpass{exe}"));
    let dest = manifest_dir
        .join("binaries")
        .join(format!("memegit-askpass-{target}{exe}"));
    copy_if_changed(&built, &dest);
}

/// Copies `from` to `to`, leaving `to` untouched when it already holds the same bytes;
/// a failure panics, which fails the build.
fn copy_if_changed(from: &Path, to: &Path) {
    let new = std::fs::read(from).expect("read the built memegit-askpass");
    if std::fs::read(to).is_ok_and(|old| old == new) {
        return;
    }
    std::fs::create_dir_all(to.parent().expect("binaries folder")).expect("create binaries/");
    // Copied, not written, so the execute permission comes along.
    std::fs::copy(from, to).expect("copy memegit-askpass into binaries/");
}

/// The environment variable `name`, which cargo sets for build scripts; panics when it is
/// missing or not Unicode.
fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("cargo sets {name} for build scripts"))
}

//! Builds the askpass helper before `tauri_build` runs, because Tauri's
//! `bundle.externalBin` needs it at `binaries/perseus-askpass-<target triple>` both to
//! copy it beside the app's binary (development, tests) and to bundle it.

use std::path::{Path, PathBuf};
use std::process::Command;

// The linker argument for the main thread's stack: in a file of its own so the app's
// library can include it in its tests (a build script's own tests never run).
#[path = "build/stack.rs"]
mod stack;
use stack::stack_link_arg;

fn main() {
    build_askpass();
    main_thread_stack();
    tauri_build::build()
}

/// Windows targets: links the app's binary (`GitPerseus`, this package's only `[[bin]]`) with
/// a [`stack::MAIN_THREAD_STACK`] stack reserve. `-bins` keeps it off the library, its tests and
/// the askpass helper (another package, built by [`build_askpass`]); threads started through
/// Rust ask for their own size and keep it, while threads native code makes with the default
/// size also get 8 MiB reserved (address space only). Decided from the target cargo names, since this script
/// runs on the host. Nothing for any other target.
fn main_thread_stack() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if let Some(arg) = stack_link_arg(&os, &target_env) {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}

/// Runs `cargo build --release -p perseus-askpass` for the target being built, in a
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
            "perseus-askpass",
            "--target",
        ])
        .arg(&target)
        .arg("--target-dir")
        .arg(&target_dir)
        // Clippy and coverage wrappers are for the outer build only.
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("run cargo to build perseus-askpass");
    assert!(status.success(), "building perseus-askpass failed");

    let exe = std::env::consts::EXE_SUFFIX;
    let built = target_dir
        .join(&target)
        .join("release")
        .join(format!("perseus-askpass{exe}"));
    let dest = manifest_dir
        .join("binaries")
        .join(format!("perseus-askpass-{target}{exe}"));
    copy_if_changed(&built, &dest);
}

/// Copies `from` to `to`, leaving `to` untouched when it already holds the same bytes;
/// a failure panics, which fails the build.
fn copy_if_changed(from: &Path, to: &Path) {
    let new = std::fs::read(from).expect("read the built perseus-askpass");
    if std::fs::read(to).is_ok_and(|old| old == new) {
        return;
    }
    std::fs::create_dir_all(to.parent().expect("binaries folder")).expect("create binaries/");
    // Copied, not written, so the execute permission comes along.
    std::fs::copy(from, to).expect("copy perseus-askpass into binaries/");
}

/// The environment variable `name`, which cargo sets for build scripts; panics when it is
/// missing or not Unicode.
fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("cargo sets {name} for build scripts"))
}

//! The linker argument that gives the app's main thread its stack on Windows. Included by
//! `build.rs`, which prints it, and by the app's library in its tests (`lib.rs`), which run
//! the cases below: a build script's own tests never run.

/// The stack the app's main thread is given on Windows: 8 MiB, what macOS gives it. The
/// linker's default there is 1 MiB, and Tauri runs a command's invoke handler, which
/// builds the command's future, on the thread that delivered the call: the main thread,
/// since WebView2 raises the event carrying the call on the webview's thread and wry calls
/// Tauri inside it (`wry` `src/webview2/mod.rs`).
pub const MAIN_THREAD_STACK: u32 = 8 * 1024 * 1024;

/// The linker argument that sets the main thread's stack reserve for target `os` with
/// toolchain `target_env`: MSVC's `link.exe` and GNU `ld` spell it differently. `None`
/// off Windows, and for a Windows toolchain neither of them (whose linker is unknown here).
pub fn stack_link_arg(os: &str, target_env: &str) -> Option<String> {
    match (os, target_env) {
        ("windows", "msvc") => Some(format!("/STACK:{MAIN_THREAD_STACK}")),
        ("windows", "gnu") => Some(format!("-Wl,--stack,{MAIN_THREAD_STACK}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::stack_link_arg;

    /// MSVC's linker and GNU's take the 8 MiB reserve each in their own spelling; macOS,
    /// Linux and a Windows toolchain that is neither get nothing.
    #[test]
    fn only_windows_targets_get_a_stack_argument() {
        assert_eq!(
            stack_link_arg("windows", "msvc").as_deref(),
            Some("/STACK:8388608")
        );
        assert_eq!(
            stack_link_arg("windows", "gnu").as_deref(),
            Some("-Wl,--stack,8388608")
        );
        assert_eq!(stack_link_arg("macos", ""), None);
        assert_eq!(stack_link_arg("linux", "gnu"), None);
        assert_eq!(stack_link_arg("windows", ""), None);
    }
}

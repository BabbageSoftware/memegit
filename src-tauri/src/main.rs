//! The `perseus` binary. Everything the app does is in the library crate (`perseus_lib`,
//! `lib.rs`); this file only starts it.

// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Runs the app until it exits.
fn main() {
    perseus_lib::run()
}

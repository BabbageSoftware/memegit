//! Tauri shell: registers typed commands and starts the window.

use tauri_specta::{Builder, collect_commands};

/// The app's version, as built.
#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Every command and type the interface can reach; also the source of `src/ipc/bindings.ts`.
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![app_version])
        .typ::<memegit_core::CoreError>()
}

pub fn run() {
    let builder = specta_builder();
    tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running memegit");
}

#[cfg(test)]
mod tests {
    use specta_typescript::Typescript;

    const BINDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/ipc/bindings.ts");

    /// Fails when `src/ipc/bindings.ts` differs from what the Rust commands generate.
    /// `npm run bindings` sets `UPDATE_BINDINGS=1` to rewrite the file instead.
    #[test]
    fn bindings_are_current() {
        if std::env::var_os("UPDATE_BINDINGS").is_some() {
            super::specta_builder()
                .export(Typescript::default(), BINDINGS)
                .expect("export bindings");
            return;
        }
        let fresh =
            std::env::temp_dir().join(format!("memegit-bindings-{}.ts", std::process::id()));
        super::specta_builder()
            .export(Typescript::default(), &fresh)
            .expect("export bindings");
        let expected = std::fs::read_to_string(&fresh).expect("read fresh bindings");
        let _ = std::fs::remove_file(&fresh);
        let committed = std::fs::read_to_string(BINDINGS).unwrap_or_default();
        assert!(
            committed == expected,
            "src/ipc/bindings.ts is stale: run `npm run bindings`"
        );
    }
}

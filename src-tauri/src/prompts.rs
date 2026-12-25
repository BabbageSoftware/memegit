//! The credential prompt service's life in the app: a private folder for its
//! socket, the hub, and where the askpass helper is. Started in setup, stopped on exit.
//!
//! The socket's folder is made owner-only and randomly named; the helper is looked for
//! beside the running binary (in development builds also in the folders above it), never
//! on `PATH`. What a prompt carries, how its answer is kept out of the log and when it is
//! withdrawn are the hub's rules (`memegit_core::prompt`), not this file's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use memegit_core::Result;
use memegit_core::platform;
use memegit_core::prompt::{PromptEvent, PromptHub};

/// The askpass helper's file name, as `bundle.externalBin` places it.
const HELPER: &str = "memegit-askpass";

/// A running hub and the folder made for its socket.
pub struct PromptService {
    /// The hub serving the socket; setup hands a clone to the app's state (`use_prompts`).
    hub: Arc<PromptHub>,
    /// The owner-only folder holding the socket, removed by `stop`.
    dir: PathBuf,
}

impl PromptService {
    /// Makes a new, randomly named owner-only folder inside `parent` (short, so the
    /// socket path fits the operating system's limit) and starts the hub there.
    pub fn start(
        parent: &Path,
        on_event: impl Fn(PromptEvent) + Send + Sync + 'static,
    ) -> Result<PromptService> {
        let dir = platform::create_private_dir(parent, "memegit-")?;
        match PromptHub::start(&dir, on_event) {
            Ok(hub) => Ok(PromptService { hub, dir }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }

    /// The running hub, for setup to hand to the app's state.
    pub fn hub(&self) -> Arc<PromptHub> {
        self.hub.clone()
    }

    /// Refuses every pending prompt and removes the folder with the socket.
    pub fn stop(&self) {
        self.hub.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The askpass helper beside the running binary: in the app bundle, or in the
/// cargo target folder when run with `tauri dev`. Development builds also look in
/// the folders above, where cargo puts test binaries (`target/debug/deps/…`,
/// `target/debug/build/<crate>/<hash>/out/…`). Never searched for on `PATH`.
pub fn askpass_path() -> Option<PathBuf> {
    let levels = if cfg!(debug_assertions) { 5 } else { 0 };
    helper_near(&std::env::current_exe().ok()?, levels)
}

/// The helper in the folder of `exe` or up to `levels` folders above it.
fn helper_near(exe: &Path, levels: usize) -> Option<PathBuf> {
    let name = format!("{HELPER}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .take(levels + 1)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_found_beside_the_binary_or_within_the_levels_above() {
        let root = tempfile::tempdir().unwrap();
        let name = format!("{HELPER}{}", std::env::consts::EXE_SUFFIX);
        let profile = root.path().join("debug");
        let deep = profile.join("build/memegit/hash/out");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(helper_near(&profile.join("memegit"), 5), None);

        std::fs::write(profile.join(&name), "").unwrap();
        let found = Some(profile.join(&name));
        assert_eq!(helper_near(&profile.join("memegit"), 0), found);
        assert_eq!(helper_near(&deep.join("memegit_lib-123"), 5), found);
        assert_eq!(helper_near(&deep.join("memegit_lib-123"), 3), None);
    }

    #[test]
    fn the_helper_is_built_for_development_and_tests() {
        assert!(
            askpass_path().is_some(),
            "build.rs places it in the target folder"
        );
    }

    #[test]
    fn stopping_removes_the_private_folder() {
        let parent = tempfile::tempdir().unwrap();
        let service = PromptService::start(parent.path(), |_| {}).unwrap();
        let dir = service.hub.socket_path().parent().unwrap().to_path_buf();
        assert!(dir.starts_with(parent.path()));
        assert!(service.hub.socket_path().exists());
        service.stop();
        assert!(!dir.exists());
    }
}

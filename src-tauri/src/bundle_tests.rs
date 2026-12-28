//! The bundle configuration as the Tauri build reads it for each system: `tauri.conf.json`,
//! merged with `tauri.<system>.conf.json` when that file exists (JSON Merge Patch), read by
//! the same `tauri-utils` code `tauri-build` uses, then parsed into its `Config`, which
//! refuses an unknown key at every level. The Windows installer's settings live in the
//! Windows file only, so the macOS bundle reads the shared file alone, as before.

use std::path::Path;

use serde_json::{Value, json};
use tauri::utils::config::parse::read_from;
use tauri::utils::config::{
    BundleTarget, BundleType, Config, NSISInstallerMode, WebviewInstallMode,
};
use tauri::utils::platform::Target;

/// The folder holding the config files.
fn dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The configuration for `target` as the build merges it, raw and parsed, and the number
/// of files it was read from.
fn merged(target: Target) -> (Value, Config, usize) {
    let (value, paths) = read_from(target, dir()).expect("read the Tauri config");
    let config: Config = serde_json::from_value(value.clone()).expect("a valid Tauri config");
    (value, config, paths.len())
}

/// `tauri.conf.json` as written.
fn shared() -> Value {
    let text = std::fs::read_to_string(dir().join("tauri.conf.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn macos_reads_the_shared_file_alone() {
    let (value, config, files) = merged(Target::MacOS);
    assert_eq!(
        files, 1,
        "a tauri.macos.conf.json would change the macOS bundle"
    );
    assert_eq!(value, shared());
    assert_eq!(
        config.bundle.targets,
        BundleTarget::List(vec![BundleType::App, BundleType::Dmg])
    );
    // Ad-hoc: the whole bundle is sealed without a certificate.
    assert_eq!(config.bundle.macos.signing_identity.as_deref(), Some("-"));
}

#[test]
fn windows_builds_a_per_user_nsis_installer_that_fetches_webview2_only_when_missing() {
    let (value, config, files) = merged(Target::Windows);
    assert_eq!(files, 2);
    assert_eq!(
        config.bundle.targets,
        BundleTarget::List(vec![BundleType::Nsis])
    );
    let nsis = config.bundle.windows.nsis.as_ref().expect("an nsis block");
    assert_eq!(nsis.install_mode, NSISInstallerMode::CurrentUser);
    assert_eq!(
        config.bundle.windows.webview_install_mode,
        WebviewInstallMode::DownloadBootstrapper { silent: true }
    );
    assert_eq!(
        config.bundle.icon,
        vec!["icons/icon.ico".to_string(), "icons/icon.png".to_string()]
    );
    // tauri-build refuses to build for Windows without the `.ico` (the executable's resources).
    for icon in &config.bundle.icon {
        assert!(dir().join(icon).is_file(), "{icon} is missing");
    }
    // Unsigned: no certificate, no sign command.
    assert_eq!(config.bundle.windows.certificate_thumbprint, None);
    assert!(config.bundle.windows.sign_command.is_none());

    // What every system shares is the shared file's, untouched.
    let shared = shared();
    for key in ["identifier", "productName", "build", "app"] {
        assert_eq!(value[key], shared[key], "{key}");
    }
    for key in ["externalBin", "resources", "category", "macOS", "active"] {
        assert_eq!(value["bundle"][key], shared["bundle"][key], "bundle.{key}");
    }
    assert_eq!(value["identifier"], json!("com.gitperseus.app"));
}

/// The names the app's rename from memegit decided: GitPerseus for a person, `perseus` for
/// the binary, the identifier the settings folder and secret store follow, the publisher the
/// Windows installer registers; updates read from the renamed repository first, then from
/// the old address, whichever answers, with the same public key.
#[test]
fn the_app_is_gitperseus_and_reads_updates_from_both_addresses() {
    let (_, config, _) = merged(Target::MacOS);
    assert_eq!(config.product_name.as_deref(), Some("GitPerseus"));
    assert_eq!(config.main_binary_name.as_deref(), Some("perseus"));
    assert_eq!(config.identifier, "com.gitperseus.app");
    assert_eq!(config.bundle.publisher.as_deref(), Some("BabbageSoftware"));
    assert_eq!(
        shared()["plugins"]["updater"]["endpoints"],
        json!([
            "https://github.com/BabbageSoftware/perseus/releases/latest/download/latest.json",
            "https://github.com/BabbageSoftware/memegit/releases/latest/download/latest.json"
        ])
    );
}

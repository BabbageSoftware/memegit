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

/// The Windows installer's hook file, which moves a memegit 0.2.x user's shortcuts to
/// GitPerseus (`windows/installer-hooks.nsh`): what can be pinned without NSIS. The config
/// names it; it is plain ASCII with no byte-order mark (what makensis reads as is; Git keeps
/// it LF, which makensis accepts); it defines the one hook the template calls after its
/// shortcuts, and uses only macros the pinned template defines, with the arguments it uses.
/// No `startMenuFolder` is set, so the template's Start menu shortcut, and the hook's, is
/// `$SMPROGRAMS\${PRODUCTNAME}.lnk`. Whether makensis builds it and what it does on a real
/// machine is the Windows bench's (docs/develop/releasing.md).
#[test]
fn the_windows_installer_hook_is_named_ascii_and_uses_the_templates_macros() {
    let (_, config, _) = merged(Target::Windows);
    let nsis = config.bundle.windows.nsis.as_ref().expect("an nsis block");
    let hooks = nsis.installer_hooks.as_ref().expect("installer hooks");
    assert_eq!(hooks, Path::new("windows/installer-hooks.nsh"));
    assert_eq!(nsis.start_menu_folder, None);
    let bytes = std::fs::read(dir().join(hooks)).expect("the hook file");
    assert!(bytes.is_ascii(), "makensis reads it as is: ASCII only");
    assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    let text = String::from_utf8(bytes).unwrap();
    let macros: Vec<&str> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("!macro "))
        .map(|l| l.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        macros,
        ["PERSEUS_REPLACE_OLD_SHORTCUT", "NSIS_HOOK_POSTINSTALL"]
    );
    let inserted: std::collections::BTreeSet<&str> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("!insertmacro "))
        .map(|l| l.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        inserted.into_iter().collect::<Vec<_>>(),
        [
            "IsShortcutTarget",
            "PERSEUS_REPLACE_OLD_SHORTCUT",
            "SetLnkAppUserModelId"
        ]
    );
    // Nothing that removes more than a shortcut, runs a program, or can fail the install.
    let code: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with(';'))
        .collect::<Vec<_>>()
        .join("\n");
    for word in [
        "RMDir",
        "DeleteReg",
        "Exec",
        "Abort",
        "UnpinShortcut",
        "WriteReg",
        "Rename",
    ] {
        assert!(!code.contains(word), "{word} in the hook file");
    }
    assert_eq!(code.matches("Delete \"").count(), 1);

    // The pinned template (in the CLI's binary, as `npm ci` installs it for this system)
    // calls the hook after its shortcuts and defines the macros with these parameters.
    let Some(template) = cli_binary() else {
        panic!("no @tauri-apps/cli binary under node_modules: run npm ci");
    };
    let find = |needle: &str| {
        template
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    };
    for needle in [
        "!ifmacrodef NSIS_HOOK_POSTINSTALL\n    !insertmacro NSIS_HOOK_POSTINSTALL",
        "!macro IsShortcutTarget shortcut target",
        "!macro SetLnkAppUserModelId shortcut",
        "CreateShortcut \"$SMPROGRAMS\\${PRODUCTNAME}.lnk\" \"$INSTDIR\\${MAINBINARYNAME}.exe\"\n    !insertmacro SetLnkAppUserModelId \"$SMPROGRAMS\\${PRODUCTNAME}.lnk\"",
        "CreateShortcut \"$DESKTOP\\${PRODUCTNAME}.lnk\" \"$INSTDIR\\${MAINBINARYNAME}.exe\"\n  !insertmacro SetLnkAppUserModelId \"$DESKTOP\\${PRODUCTNAME}.lnk\"",
        "!define UNINSTKEY \"${WINDOWSUNINSTKEY}\\${PRODUCTNAME}\"",
        "WriteRegStr SHCTX \"${UNINSTKEY}\" \"MainBinaryName\" \"${MAINBINARYNAME}.exe\"",
        "WriteRegStr SHCTX \"${UNINSTKEY}\" \"InstallLocation\" \"$\\\"$INSTDIR$\\\"\"",
        "!define WINDOWSUNINSTKEY \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\"",
    ] {
        assert!(find(needle), "the pinned template lacks: {needle}");
    }
}

/// The bytes of the Tauri CLI's native binary for this system, which holds the NSIS template.
fn cli_binary() -> Option<Vec<u8>> {
    let tauri = dir().join("../node_modules/@tauri-apps");
    for entry in std::fs::read_dir(tauri).ok()?.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("cli-") {
            continue;
        }
        for file in std::fs::read_dir(entry.path()).ok()?.flatten() {
            if file.path().extension().is_some_and(|e| e == "node") {
                return std::fs::read(file.path()).ok();
            }
        }
    }
    None
}

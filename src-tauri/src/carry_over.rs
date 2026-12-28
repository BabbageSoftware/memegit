//! What the app carries over, once, from the copy it was before its rename (memegit, up to
//! 0.2.2), whose folders were named after the identifier `com.memegit.app`: in the same
//! parent folders as this app's (`~/Library/Application Support` on macOS; `%APPDATA%` and
//! `%LOCALAPPDATA%` on Windows).
//!
//! Carried: the settings file (theme, recent repositories, open tabs, graph commit limit,
//! merge fast-forward, pull mode, auto fetch interval, priority branches, automatic
//! conflict resolution, automatic updates), read as untrusted as the app's own file and
//! written anew in this app's folder; and the app's SSH key pair
//! ([`perseus_core::github::key::carry`]). Not carried: the GitHub sign-in (the old app's
//! secret store item is never read), the crash log, a `settings.json.bad`, leftover
//! temporary files, and the old app's web view data (the interface keeps nothing there).
//! The old folders are never changed.
//!
//! When: at every start while this app's folder has no settings file (nothing at that name,
//! a link included). When the old app's folder held a settings file, or a key was carried,
//! the step ends by writing this app's settings file (the old settings, or the defaults
//! when the old file was refused), so in practice it runs once; if that file is deleted
//! later (the whole folder, say), the next start carries again. With an old folder that
//! holds neither, nothing is written and the look is repeated at each start (two missing
//! files). A failure carries less, and never stops the launch.
//!
//! Interrupted: the key is on the disk, names included, before the settings file is written,
//! and the settings file is written to a temporary name and synced before it takes its name;
//! so after a crash or a power loss the next start either finds the step done or does it
//! again. What a stopped key carry left is cleared then (`key::carry`); a settings
//! temporary file is removed by the settings read, as any other (`settings::read`).

use std::path::{Path, PathBuf};

use crate::settings::{self, Settings};

/// The identifier the app had before its rename; its settings and local data folders were
/// named after it.
pub const OLD_IDENTIFIER: &str = "com.memegit.app";

/// The largest old settings file read: far above any real one (a few kilobytes, a large
/// one with many priority lists tens of kilobytes).
const MAX_OLD_SETTINGS: u64 = 4 * 1024 * 1024;

/// What [`carry_over`] carried.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Carried {
    /// The old settings were carried and written to this app's folder.
    pub settings: bool,
    /// The old SSH key pair was carried.
    pub key: bool,
}

/// Carries over the old app's settings and SSH key into `config_dir` (Tauri's
/// `app_config_dir`) and the key folder [`perseus_core::platform::key_parent`] names for it
/// and `local_data_dir` (Tauri's `app_local_data_dir`), as the module says. Called at
/// launch, before the settings are read.
pub fn carry_over(config_dir: &Path, local_data_dir: &Path) -> Carried {
    let mut carried = Carried::default();
    if std::fs::symlink_metadata(config_dir.join(settings::FILE)).is_ok() {
        return carried;
    }
    let (Some(old_config), Some(old_local)) = (old_folder(config_dir), old_folder(local_data_dir))
    else {
        return carried;
    };
    // The key first: the settings file written last is what says the step is done.
    let key_folder = perseus_core::github::key::KEY_FOLDER;
    let old_keys = perseus_core::platform::key_parent(&old_config, &old_local).join(key_folder);
    let new_keys = perseus_core::platform::key_parent(config_dir, local_data_dir).join(key_folder);
    carried.key = perseus_core::github::key::carry(&old_keys, &new_keys).unwrap_or(false);
    let old_file = old_config.join(settings::FILE);
    let had_file = std::fs::symlink_metadata(&old_file).is_ok();
    match read_old_settings(&old_file) {
        Some(old) => carried.settings = settings::save(config_dir, &old, true).is_ok(),
        // Written so the step is not tried again; the old file stays as it is.
        None if had_file || carried.key => {
            let _ = settings::save(config_dir, &Settings::default(), true);
        }
        None => {}
    }
    if had_file && !carried.settings {
        eprintln!("perseus: the settings of memegit were not carried over; defaults are used");
    }
    // `settings::save` reached the disk with the file's bytes; its new name too, so a power
    // loss cannot undo the mark after the key it follows.
    #[cfg(unix)]
    let _ = std::fs::File::open(config_dir).and_then(|f| f.sync_all());
    carried
}

/// The old app's folder beside `dir` (this app's folder): `OLD_IDENTIFIER` in `dir`'s
/// parent, resolved to the path with no link in it, so that nothing below it can be
/// reached through a link without [`perseus_core::platform::open_no_follow`] refusing it.
/// `None` when the parent cannot be resolved.
fn old_folder(dir: &Path) -> Option<PathBuf> {
    let parent = perseus_core::platform::canonical(dir.parent()?).ok()?;
    Some(parent.join(OLD_IDENTIFIER))
}

/// The settings in the old app's settings file `file`, read as the app reads its own
/// ([`settings::parse`]), once it is a regular file reached with no link anywhere in its
/// path and at most [`MAX_OLD_SETTINGS`] bytes; `None` otherwise, or when it cannot be read.
fn read_old_settings(file: &Path) -> Option<Settings> {
    use std::io::Read;
    let opened = perseus_core::platform::open_no_follow(file).ok()?;
    let meta = opened.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_OLD_SETTINGS {
        return None;
    }
    let mut bytes = Vec::new();
    opened
        .take(MAX_OLD_SETTINGS + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_OLD_SETTINGS {
        return None;
    }
    settings::parse(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use perseus_core::github::key;

    /// A parent folder (with no link in its path) holding nothing yet, and this app's
    /// config and local data folders in it, as on macOS (one folder for both).
    struct Folders {
        _tmp: tempfile::TempDir,
        parent: PathBuf,
    }

    impl Folders {
        fn new() -> Folders {
            let tmp = tempfile::tempdir().unwrap();
            let parent = perseus_core::platform::canonical(tmp.path()).unwrap();
            Folders { _tmp: tmp, parent }
        }
        fn new_dir(&self) -> PathBuf {
            self.parent.join("com.gitperseus.app")
        }
        fn old_dir(&self) -> PathBuf {
            self.parent.join(OLD_IDENTIFIER)
        }
        fn carry(&self) -> Carried {
            carry_over(&self.new_dir(), &self.new_dir())
        }
        /// Writes `bytes` as the old app's settings file.
        fn old_settings(&self, bytes: &[u8]) {
            std::fs::create_dir_all(self.old_dir()).unwrap();
            std::fs::write(self.old_dir().join("settings.json"), bytes).unwrap();
        }
        fn new_settings(&self) -> Option<Settings> {
            std::fs::read(self.new_dir().join("settings.json"))
                .ok()
                .map(|bytes| serde_json::from_slice(&bytes).unwrap())
        }
    }

    /// Every file under `dir`, with its bytes, sorted by path.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d).unwrap() {
                let path = entry.unwrap().path();
                if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                    stack.push(path);
                } else {
                    out.push((path.clone(), std::fs::read(&path).unwrap_or_default()));
                }
            }
        }
        out.sort();
        out
    }

    /// A settings file as memegit 0.2.2 wrote it, with a few values the app's own read
    /// drops or corrects (a priority entry that is no branch name, an interval out of
    /// range, a field it does not know).
    const OLD: &str = r#"{
  "theme": "Dark",
  "recent": ["/Users/me/src/a", "/Users/me/src/b"],
  "open_tabs": ["/Users/me/src/b"],
  "active_tab": 0,
  "graph_commit_limit": 2500,
  "merge_fast_forward": true,
  "pull_mode": "Rebase",
  "auto_fetch_seconds": 5,
  "priority_branches": {"/Users/me/src/a/.git": ["main", "-bad", "develop"]},
  "auto_resolve_conflicts": false,
  "auto_update": true,
  "something_new": 1
}"#;

    #[test]
    fn the_old_settings_are_carried_once_checked_as_the_apps_own() {
        let f = Folders::new();
        f.old_settings(OLD.as_bytes());
        let before = snapshot(&f.old_dir());
        assert_eq!(
            f.carry(),
            Carried {
                settings: true,
                key: false
            }
        );
        let expected: Settings = serde_json::from_str(OLD).unwrap();
        assert_eq!(f.new_settings(), Some(expected.clone()));
        assert_eq!(expected.auto_fetch_seconds, 10, "brought into range");
        assert_eq!(
            expected.priority_branches["/Users/me/src/a/.git"],
            ["main", "develop"]
        );
        assert!(
            !std::fs::read_to_string(f.new_dir().join("settings.json"))
                .unwrap()
                .contains("something_new"),
            "written anew, not copied"
        );
        assert_eq!(
            snapshot(&f.old_dir()),
            before,
            "the old folder is unchanged"
        );
        // Once: a later change of the old file is not carried again.
        f.old_settings(br#"{"theme": "Light"}"#);
        assert_eq!(f.carry(), Carried::default());
        assert_eq!(f.new_settings(), Some(expected));
    }

    #[test]
    fn a_settings_file_of_the_new_app_stops_it() {
        let f = Folders::new();
        f.old_settings(OLD.as_bytes());
        std::fs::create_dir_all(f.new_dir()).unwrap();
        std::fs::write(f.new_dir().join("settings.json"), b"{}").unwrap();
        assert_eq!(f.carry(), Carried::default());
        assert_eq!(
            std::fs::read(f.new_dir().join("settings.json")).unwrap(),
            b"{}"
        );
    }

    #[test]
    fn with_no_old_folder_nothing_is_written() {
        let f = Folders::new();
        assert_eq!(f.carry(), Carried::default());
        assert!(!f.new_dir().exists());
    }

    /// An old file that is refused gives the defaults, written so the step is not tried
    /// again; the old file is left as it is.
    #[test]
    fn a_refused_old_file_gives_the_defaults_once() {
        let mut large = br#"{"recent": [""#.to_vec();
        large.resize(MAX_OLD_SETTINGS as usize + 1, b'a');
        large.extend_from_slice(br#""]}"#);
        for (why, bytes) in [
            ("not JSON", b"not json".to_vec()),
            ("not an object", b"[1, 2]".to_vec()),
            ("too large", large),
        ] {
            let f = Folders::new();
            f.old_settings(&bytes);
            assert_eq!(f.carry(), Carried::default(), "{why}");
            assert_eq!(f.new_settings(), Some(Settings::default()), "{why}");
            assert_eq!(
                std::fs::read(f.old_dir().join("settings.json")).unwrap(),
                bytes,
                "{why}"
            );
            assert!(!f.old_dir().join("settings.json.bad").exists(), "{why}");
        }
    }

    /// A link at the old folder's name or at its settings file is not followed.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_old_folder_is_not_followed() {
        // The settings file a link.
        let f = Folders::new();
        let elsewhere = f.parent.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("settings.json"), OLD).unwrap();
        std::fs::create_dir_all(f.old_dir()).unwrap();
        std::os::unix::fs::symlink(
            elsewhere.join("settings.json"),
            f.old_dir().join("settings.json"),
        )
        .unwrap();
        assert_eq!(f.carry(), Carried::default());
        assert_eq!(f.new_settings(), Some(Settings::default()));
        // The old folder a link.
        let f = Folders::new();
        let elsewhere = f.parent.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("settings.json"), OLD).unwrap();
        std::os::unix::fs::symlink(&elsewhere, f.old_dir()).unwrap();
        assert_eq!(f.carry(), Carried::default());
        assert_eq!(f.new_settings(), Some(Settings::default()));
    }

    /// A pair as `key::generate` makes it, under the old names, with made-up bytes of the
    /// right shape (no ssh-keygen needed).
    fn old_key(dir: &Path) -> Vec<u8> {
        std::fs::create_dir_all(dir).unwrap();
        let private =
            b"-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
        std::fs::write(dir.join(key::OLD_KEY_FILE), private).unwrap();
        std::fs::write(
            dir.join(format!("{}.pub", key::OLD_KEY_FILE)),
            b"ssh-ed25519 AAAAC3Nza memegit\n",
        )
        .unwrap();
        private.to_vec()
    }

    #[test]
    fn the_ssh_key_is_carried_with_the_settings() {
        let f = Folders::new();
        f.old_settings(OLD.as_bytes());
        let old_ssh =
            perseus_core::platform::key_parent(&f.old_dir(), &f.old_dir()).join(key::KEY_FOLDER);
        let private = old_key(&old_ssh);
        let before = snapshot(&f.old_dir());
        assert_eq!(
            f.carry(),
            Carried {
                settings: true,
                key: true
            }
        );
        let new_ssh =
            perseus_core::platform::key_parent(&f.new_dir(), &f.new_dir()).join(key::KEY_FOLDER);
        assert_eq!(std::fs::read(key::private_path(&new_ssh)).unwrap(), private);
        assert_eq!(
            std::fs::read_to_string(key::public_path(&new_ssh)).unwrap(),
            "ssh-ed25519 AAAAC3Nza memegit\n"
        );
        assert_eq!(snapshot(&f.old_dir()), before);
    }

    /// Windows keeps the key in the local data folder, the settings in the roaming one:
    /// each old folder is found beside its new one.
    #[test]
    fn each_old_folder_is_found_beside_its_new_one() {
        let f = Folders::new();
        let (roaming, local) = (f.parent.join("Roaming"), f.parent.join("Local"));
        let (config, local_data) = (
            roaming.join("com.gitperseus.app"),
            local.join("com.gitperseus.app"),
        );
        let (old_config, old_local) = (roaming.join(OLD_IDENTIFIER), local.join(OLD_IDENTIFIER));
        std::fs::create_dir_all(&old_config).unwrap();
        std::fs::write(old_config.join("settings.json"), OLD).unwrap();
        let old_ssh =
            perseus_core::platform::key_parent(&old_config, &old_local).join(key::KEY_FOLDER);
        old_key(&old_ssh);
        std::fs::create_dir_all(&local).unwrap();
        assert_eq!(
            carry_over(&config, &local_data),
            Carried {
                settings: true,
                key: true
            }
        );
        let new_ssh =
            perseus_core::platform::key_parent(&config, &local_data).join(key::KEY_FOLDER);
        assert!(key::exists(&new_ssh));
        assert!(config.join("settings.json").is_file());
    }

    /// A key carried without an old settings file still ends the step: the defaults are
    /// written, so a key removed later is not carried again.
    #[test]
    fn a_key_alone_is_carried_once() {
        let f = Folders::new();
        let old_ssh =
            perseus_core::platform::key_parent(&f.old_dir(), &f.old_dir()).join(key::KEY_FOLDER);
        old_key(&old_ssh);
        assert_eq!(
            f.carry(),
            Carried {
                settings: false,
                key: true
            }
        );
        assert_eq!(f.new_settings(), Some(Settings::default()));
        let new_ssh =
            perseus_core::platform::key_parent(&f.new_dir(), &f.new_dir()).join(key::KEY_FOLDER);
        key::remove(&new_ssh).unwrap();
        assert_eq!(f.carry(), Carried::default());
        assert!(!key::exists(&new_ssh));
    }

    /// A new folder that cannot be written carries nothing and does not panic: the app
    /// then starts with the defaults.
    #[cfg(unix)]
    #[test]
    fn a_failed_write_carries_nothing_and_does_not_stop_the_launch() {
        use std::os::unix::fs::PermissionsExt;
        let f = Folders::new();
        f.old_settings(OLD.as_bytes());
        std::fs::create_dir_all(f.new_dir()).unwrap();
        std::fs::set_permissions(f.new_dir(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let carried = f.carry();
        std::fs::set_permissions(f.new_dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(carried, Carried::default());
        assert_eq!(settings::read(&f.new_dir()).unwrap(), Settings::default());
    }

    /// A start stopped after the key was carried and before the settings file was written:
    /// the next start finds the key in place, carries the settings, and the step is done.
    #[test]
    fn a_start_stopped_before_the_settings_file_finishes_at_the_next() {
        let f = Folders::new();
        f.old_settings(OLD.as_bytes());
        let old_ssh =
            perseus_core::platform::key_parent(&f.old_dir(), &f.old_dir()).join(key::KEY_FOLDER);
        let private = old_key(&old_ssh);
        let new_ssh =
            perseus_core::platform::key_parent(&f.new_dir(), &f.new_dir()).join(key::KEY_FOLDER);
        assert!(key::carry(&old_ssh, &new_ssh).unwrap());
        assert_eq!(
            f.carry(),
            Carried {
                settings: true,
                key: false
            }
        );
        assert_eq!(std::fs::read(key::private_path(&new_ssh)).unwrap(), private);
        assert_eq!(f.carry(), Carried::default());
    }
}

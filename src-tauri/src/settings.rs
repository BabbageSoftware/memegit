//! The settings file: theme, recent repositories, the open tabs, how many commits a
//! graph loads, whether a merge fast-forwards, how a pull joins the upstream, how often to
//! fetch in the background, each repository's priority branches, whether conflicted
//! files are resolved automatically, and whether updates install automatically.
//!
//! Lives at `<app_config_dir>/settings.json`. Every function that reads or writes the file
//! takes the directory, so the logic runs in tests without an app.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::Path;

use perseus_core::graph::priority_glob;
use perseus_core::write::conflict_ops::create_temp;
use perseus_core::write::remote_ops::PullMode;
use perseus_core::{CoreError, ErrorKind, Result};
use serde::{Deserialize, Serialize};

/// The settings file's name, in the app's config folder.
pub(crate) const FILE: &str = "settings.json";

/// Commits a repository's graph loads unless the settings say otherwise.
pub const DEFAULT_GRAPH_COMMIT_LIMIT: u32 = 1000;
/// The commit limits allowed.
pub const GRAPH_COMMIT_LIMITS: RangeInclusive<u32> = 100..=100_000;

/// Seconds between background fetches unless the settings say otherwise.
pub const DEFAULT_AUTO_FETCH_SECONDS: u32 = 60;
/// The intervals allowed besides 0, which turns auto fetch off.
pub const AUTO_FETCH_SECONDS: RangeInclusive<u32> = 10..=3600;

/// The most branches a repository's priority list holds.
pub const MAX_PRIORITY_BRANCHES: usize = 16;

/// The persisted settings. Unknown or missing fields fall back to defaults.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The interface's colours: `System` by default, and for a saved value that is not
    /// one of the three.
    #[serde(deserialize_with = "theme_or_system")]
    pub theme: Theme,
    /// Working tree paths, most recently opened first.
    pub recent: Vec<String>,
    /// Working tree paths of the open tabs, in tab order.
    pub open_tabs: Vec<String>,
    /// Index into `open_tabs`.
    pub active_tab: usize,
    /// The most commits each repository's graph loads, newest first: within
    /// [`GRAPH_COMMIT_LIMITS`], [`DEFAULT_GRAPH_COMMIT_LIMIT`] by default.
    #[serde(deserialize_with = "commit_limit_or_default")]
    pub graph_commit_limit: u32,
    /// Whether a merge moves the current branch forward when it has nothing of its own;
    /// off by default: every merge makes a merge commit.
    #[serde(deserialize_with = "true_or_false")]
    pub merge_fast_forward: bool,
    /// How a pull joins the upstream when the person does not choose: fast-forward if
    /// possible by default, and for a file written before the setting existed.
    #[serde(deserialize_with = "pull_mode_or_default")]
    pub pull_mode: PullMode,
    /// Seconds between background fetches of the active tab's repository; 0 turns them
    /// off, anything else is within [`AUTO_FETCH_SECONDS`]. [`DEFAULT_AUTO_FETCH_SECONDS`]
    /// by default, and for a file written before the setting existed.
    #[serde(deserialize_with = "auto_fetch_or_default")]
    pub auto_fetch_seconds: u32,
    /// Each repository's priority branches, most significant first: local branch short
    /// names, at most [`MAX_PRIORITY_BRANCHES`], keyed by the repository's canonical common
    /// git directory, so every worktree of a repository shares one list. A repository
    /// with no list has no key.
    #[serde(deserialize_with = "priority_lists")]
    pub priority_branches: BTreeMap<String, Vec<String>>,
    /// Whether the conflicted files of an operation the app ran are resolved
    /// automatically when it stops (nothing is accepted without a press); on by default,
    /// and for a file written before the setting existed.
    #[serde(deserialize_with = "false_or_true")]
    pub auto_resolve_conflicts: bool,
    /// Whether a new version of GitPerseus is downloaded in the background and installed when
    /// the app quits, without asking: `None` until the person answers the question asked
    /// at the first start (and for a file written before the setting existed, or a value
    /// that is not `true` or `false`).
    #[serde(deserialize_with = "bool_or_unasked")]
    pub auto_update: Option<bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            recent: Vec::new(),
            open_tabs: Vec::new(),
            active_tab: 0,
            graph_commit_limit: DEFAULT_GRAPH_COMMIT_LIMIT,
            merge_fast_forward: false,
            pull_mode: PullMode::default(),
            auto_fetch_seconds: DEFAULT_AUTO_FETCH_SECONDS,
            priority_branches: BTreeMap::new(),
            auto_resolve_conflicts: true,
            auto_update: None,
        }
    }
}

/// The interface's colours: light, dark, or following the system.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, Default, PartialEq)]
pub enum Theme {
    /// The system's appearance, followed as it changes (the default).
    #[default]
    System,
    /// Light, whatever the system's appearance.
    Light,
    /// Dark, whatever the system's appearance.
    Dark,
}

/// A theme as saved; a hand-edited value that is not one of the three is `System`,
/// and the rest of the file is kept.
fn theme_or_system<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Theme, D::Error> {
    Ok(match serde_json::Value::deserialize(d)?.as_str() {
        Some("Light") => Theme::Light,
        Some("Dark") => Theme::Dark,
        _ => Theme::System,
    })
}

/// A pull mode as saved; a hand-edited value that is not one of the three is the default,
/// and the rest of the file is kept.
fn pull_mode_or_default<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<PullMode, D::Error> {
    Ok(match serde_json::Value::deserialize(d)?.as_str() {
        Some("FfOnly") => PullMode::FfOnly,
        Some("Rebase") => PullMode::Rebase,
        _ => PullMode::FfIfPossible,
    })
}

/// A commit limit as saved: a number outside [`GRAPH_COMMIT_LIMITS`] is brought to its
/// nearest end, anything else is the default, and the rest of the file is kept.
fn commit_limit_or_default<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<u32, D::Error> {
    let (min, max) = (*GRAPH_COMMIT_LIMITS.start(), *GRAPH_COMMIT_LIMITS.end());
    Ok(match serde_json::Value::deserialize(d)?.as_f64() {
        Some(n) if n.is_finite() => n.round().clamp(f64::from(min), f64::from(max)) as u32,
        _ => DEFAULT_GRAPH_COMMIT_LIMIT,
    })
}

/// `seconds` as an auto fetch interval: rounded; 0 stays 0 (off), anything else is
/// brought into [`AUTO_FETCH_SECONDS`].
pub fn auto_fetch_seconds(seconds: f64) -> u32 {
    let (min, max) = (*AUTO_FETCH_SECONDS.start(), *AUTO_FETCH_SECONDS.end());
    match seconds.round() {
        0.0 => 0,
        n => n.clamp(f64::from(min), f64::from(max)) as u32,
    }
}

/// An auto fetch interval as saved: a number as [`auto_fetch_seconds`] keeps it,
/// anything else the default, and the rest of the file is kept.
fn auto_fetch_or_default<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<u32, D::Error> {
    Ok(match serde_json::Value::deserialize(d)?.as_f64() {
        Some(n) if n.is_finite() => auto_fetch_seconds(n),
        _ => DEFAULT_AUTO_FETCH_SECONDS,
    })
}

/// The priority lists as saved: anything but an object is none, a key whose value is not
/// a list is dropped, and each list keeps only its strings that are branch names or
/// patterns the list accepts (`priority_glob::is_entry`), the first of repeats, at most [`MAX_PRIORITY_BRANCHES`]; a list left empty is dropped. The
/// rest of the file is kept.
fn priority_lists<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, Vec<String>>, D::Error> {
    let serde_json::Value::Object(lists) = serde_json::Value::deserialize(d)? else {
        return Ok(BTreeMap::new());
    };
    Ok(lists
        .into_iter()
        .filter_map(|(key, list)| {
            let serde_json::Value::Array(list) = list else {
                return None;
            };
            let mut names: Vec<String> = Vec::new();
            for name in list.iter().filter_map(serde_json::Value::as_str) {
                if names.len() == MAX_PRIORITY_BRANCHES {
                    break;
                }
                if priority_glob::is_entry(name) && !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
            (!names.is_empty()).then_some((key, names))
        })
        .collect())
}

/// A switch as saved: anything but `true` is off, and the rest of the file is kept.
fn true_or_false<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)? == serde_json::Value::Bool(true))
}

/// An answer as saved: `true` or `false`; anything else is not yet asked, and the rest of
/// the file is kept.
fn bool_or_unasked<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<bool>, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool())
}

/// A switch that is on unless saved as `false`; anything else is on, and the rest of the
/// file is kept.
fn false_or_true<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)? != serde_json::Value::Bool(false))
}

/// Reads the settings in `dir`, as [`read`] does; defaults when the file cannot be read.
#[cfg(test)]
pub fn load(dir: &Path) -> Settings {
    read(dir).unwrap_or_default()
}

/// How long ago a leftover temporary file must have been last modified for a launch to
/// remove it: longer than any save takes, so the file of a save another running copy of
/// the app has in flight is never taken.
const LEFTOVER_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Whether `name` is exactly a name `create_temp` makes: `.perseus-`, 12 lowercase hex
/// digits, `.tmp`.
fn is_leftover_name(name: &str) -> bool {
    name.strip_prefix(".perseus-")
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .is_some_and(|hex| {
            hex.len() == 12 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// Removes from `dir` the temporary files saves left when the app was ended between
/// making one and renaming it: each entry whose name [`is_leftover_name`], that is a
/// regular file by `symlink_metadata` (a symbolic link is neither followed nor removed),
/// and that was last modified more than [`LEFTOVER_AGE`] ago. A failure to list the folder,
/// read an entry or remove it is ignored.
fn remove_leftovers(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(is_leftover_name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age > LEFTOVER_AGE);
        if meta.file_type().is_file() && old {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Reads the settings in `dir`. A missing file gives defaults; one that is not settings
/// (not JSON) is kept as `settings.json.bad` and defaults are used, so a bad file never
/// stops launch. Any other error (no permission, an I/O error) is returned, and the file
/// is left as it is: it may hold the person's settings, which a save must not replace.
/// First removes the old temporary files of saves that never ended ([`remove_leftovers`]).
pub fn read(dir: &Path) -> std::io::Result<Settings> {
    remove_leftovers(dir);
    let path = dir.join(FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(e),
    };
    match parse(&bytes) {
        Some(settings) => Ok(settings),
        None => {
            // Keep the unreadable file for the user; a failed rename only loses the copy.
            let _ = std::fs::rename(&path, dir.join(format!("{FILE}.bad")));
            Ok(Settings::default())
        }
    }
}

/// The settings in a settings file's `bytes`, each field checked as its `deserialize_with`
/// says (a value out of range brought in or dropped, an unknown field ignored); `None` when
/// they are not a JSON object of settings. The one parse of a settings file, the app's own
/// ([`read`]) and the one carried over from before the app's rename
/// ([`crate::carry_over`]).
pub(crate) fn parse(bytes: &[u8]) -> Option<Settings> {
    serde_json::from_slice(bytes).ok()
}

/// Whether a change must be written at once: when anything but the active tab changed.
/// Every write reaches the disk (`sync_all`) before the file is replaced, so a power loss
/// never leaves an empty file; a change of the active tab alone happens on every tab click
/// and is not worth that: it is written with the next save, or at exit, and losing it to a
/// crash costs nothing.
pub fn needs_sync(saved: &Settings, next: &Settings) -> bool {
    let only_active = Settings {
        active_tab: saved.active_tab,
        ..next.clone()
    } == *saved;
    !only_active
}

/// Writes the settings to `dir` atomically: a new, randomly named file in `dir`, created
/// only if nothing has that name (so the new file is never a symbolic link, and two
/// running copies of the app never write into one file), then renamed over
/// `settings.json`. `dir` itself is used as it is: a folder that is a link is followed. A
/// rename replaces the name: when `settings.json` is a symbolic link, the link is replaced
/// by a plain file and what it pointed to is left as it was. `sync`: the file reaches the
/// disk (`sync_all`) before the rename. On a failure the new file is removed.
pub fn save(dir: &Path, settings: &Settings, sync: bool) -> Result<()> {
    let path = dir.join(FILE);
    let fail = |e| io_error(&path, e);
    let json = serde_json::to_vec_pretty(settings).map_err(|e| fail(std::io::Error::other(e)))?;
    std::fs::create_dir_all(dir).map_err(fail)?;
    let (tmp, mut file) = create_temp(dir).map_err(fail)?;
    let written = std::io::Write::write_all(&mut file, &json)
        .and_then(|()| if sync { file.sync_all() } else { Ok(()) });
    drop(file);
    written
        .and_then(|()| perseus_core::platform::rename_over(&tmp, &path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            fail(e)
        })
}

/// The error for a failed save of the settings to `path`: the app's sentence, with the
/// system's reason as its detail.
fn io_error(path: &Path, e: std::io::Error) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not save settings to {}.", path.display()),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_change_of_the_active_tab_is_saved_without_sync() {
        let saved = Settings {
            theme: Theme::Dark,
            recent: vec!["/a".into(), "/b".into()],
            open_tabs: vec!["/a".into(), "/b".into()],
            active_tab: 0,
            ..Settings::default()
        };
        let active = Settings {
            active_tab: 1,
            ..saved.clone()
        };
        assert!(!needs_sync(&saved, &active));
        for changed in [
            Settings {
                theme: Theme::Light,
                ..active.clone()
            },
            Settings {
                open_tabs: vec!["/a".into()],
                ..active.clone()
            },
            Settings {
                recent: vec!["/b".into()],
                ..saved.clone()
            },
        ] {
            assert!(needs_sync(&saved, &changed), "{changed:?}");
        }

        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &active, false).unwrap();
        assert_eq!(load(dir.path()), active);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Settings::default());
    }

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            theme: Theme::Dark,
            recent: vec!["/a".into(), "/b".into()],
            open_tabs: vec!["/b".into()],
            active_tab: 0,
            graph_commit_limit: 2500,
            merge_fast_forward: true,
            pull_mode: PullMode::Rebase,
            auto_fetch_seconds: 300,
            priority_branches: BTreeMap::from([(
                "/r/.git".to_string(),
                vec!["main".to_string(), "develop".to_string()],
            )]),
            auto_resolve_conflicts: false,
            auto_update: Some(true),
        };
        save(&dir.path().join("nested"), &s, true).unwrap();
        assert_eq!(load(&dir.path().join("nested")), s);
    }

    #[test]
    fn a_pull_mode_that_is_not_one_of_the_three_is_the_default_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::default().pull_mode, PullMode::FfIfPossible);
        assert_eq!(
            load(dir.path()).pull_mode,
            PullMode::FfIfPossible,
            "missing file"
        );
        for (value, mode) in [
            (r#""FfOnly""#, PullMode::FfOnly),
            (r#""Rebase""#, PullMode::Rebase),
            (r#""FfIfPossible""#, PullMode::FfIfPossible),
            (r#""rebase""#, PullMode::FfIfPossible),
            ("3", PullMode::FfIfPossible),
            ("null", PullMode::FfIfPossible),
        ] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"pull_mode": {value}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.pull_mode, mode, "{value}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{value}");
        }
    }

    #[test]
    fn an_unknown_theme_is_read_as_system_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        for theme in [r#""Sepia""#, "3", "null", r#""dark""#] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"theme": {theme}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.theme, Theme::System, "{theme}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{theme}");
        }
        std::fs::write(dir.path().join(FILE), r#"{"theme": "Dark"}"#).unwrap();
        assert_eq!(load(dir.path()).theme, Theme::Dark);
    }

    #[test]
    fn the_graph_commit_limit_defaults_to_1000_and_is_kept_in_range() {
        assert_eq!(Settings::default().graph_commit_limit, 1000);
        let dir = tempfile::tempdir().unwrap();
        for (value, limit) in [
            ("5000", 5000),
            ("100", 100),
            ("100000", 100_000),
            ("99", 100),
            ("-3", 100),
            ("100001", 100_000),
            ("1e12", 100_000),
            ("250.4", 250),
            (r#""2000""#, 1000),
            ("null", 1000),
            ("[]", 1000),
        ] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"graph_commit_limit": {value}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.graph_commit_limit, limit, "{value}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{value}");
        }
        std::fs::write(dir.path().join(FILE), r#"{"theme": "Dark"}"#).unwrap();
        assert_eq!(load(dir.path()).graph_commit_limit, 1000, "missing field");
    }

    #[test]
    fn conflicts_are_resolved_automatically_unless_the_settings_say_no() {
        assert!(Settings::default().auto_resolve_conflicts);
        let dir = tempfile::tempdir().unwrap();
        // A file written before the setting existed.
        std::fs::write(dir.path().join(FILE), r#"{"theme": "Dark"}"#).unwrap();
        assert!(load(dir.path()).auto_resolve_conflicts, "missing field");
        for (value, on) in [
            ("true", true),
            ("false", false),
            (r#""false""#, true),
            ("0", true),
            ("null", true),
        ] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"auto_resolve_conflicts": {value}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.auto_resolve_conflicts, on, "{value}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{value}");
        }
        let off = Settings {
            auto_resolve_conflicts: false,
            ..Settings::default()
        };
        assert!(needs_sync(&Settings::default(), &off));
        save(dir.path(), &off, true).unwrap();
        assert_eq!(load(dir.path()), off);
    }

    #[test]
    fn the_update_answer_is_unasked_until_saved_as_true_or_false() {
        assert_eq!(Settings::default().auto_update, None);
        let dir = tempfile::tempdir().unwrap();
        // A file written before the setting existed.
        std::fs::write(dir.path().join(FILE), r#"{"theme": "Dark"}"#).unwrap();
        assert_eq!(load(dir.path()).auto_update, None, "missing field");
        for (value, answer) in [
            ("true", Some(true)),
            ("false", Some(false)),
            (r#""true""#, None),
            ("1", None),
            ("null", None),
        ] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"auto_update": {value}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.auto_update, answer, "{value}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{value}");
        }
        let off = Settings {
            auto_update: Some(false),
            ..Settings::default()
        };
        assert!(needs_sync(&Settings::default(), &off));
        save(dir.path(), &off, true).unwrap();
        assert_eq!(load(dir.path()), off);
    }

    #[test]
    fn merges_fast_forward_only_when_the_settings_say_so() {
        assert!(!Settings::default().merge_fast_forward);
        let dir = tempfile::tempdir().unwrap();
        // A file written before the setting existed.
        std::fs::write(dir.path().join(FILE), r#"{"theme": "Dark"}"#).unwrap();
        assert!(!load(dir.path()).merge_fast_forward, "missing field");
        for (value, on) in [
            ("true", true),
            ("false", false),
            (r#""true""#, false),
            ("1", false),
            ("null", false),
        ] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"merge_fast_forward": {value}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.merge_fast_forward, on, "{value}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{value}");
        }
        let on = Settings {
            merge_fast_forward: true,
            ..Settings::default()
        };
        assert!(needs_sync(&Settings::default(), &on));
        save(dir.path(), &on, true).unwrap();
        assert_eq!(load(dir.path()), on);
    }

    #[test]
    fn auto_fetch_defaults_to_60_seconds_0_is_off_and_the_rest_is_kept_in_range() {
        assert_eq!(Settings::default().auto_fetch_seconds, 60);
        let dir = tempfile::tempdir().unwrap();
        // A file written before the setting existed.
        std::fs::write(dir.path().join(FILE), r#"{"theme": "Dark"}"#).unwrap();
        assert_eq!(load(dir.path()).auto_fetch_seconds, 60, "missing field");
        for (value, seconds) in [
            ("0", 0),
            ("10", 10),
            ("90", 90),
            ("3600", 3600),
            ("1", 10),
            ("9.4", 10),
            ("0.4", 0),
            ("-5", 10),
            ("3601", 3600),
            ("1e12", 3600),
            ("120.6", 121),
            (r#""30""#, 60),
            ("null", 60),
            ("[]", 60),
        ] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"auto_fetch_seconds": {value}, "recent": ["/a"]}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.auto_fetch_seconds, seconds, "{value}");
            assert_eq!(s.recent, vec!["/a".to_string()], "{value}");
        }
        for (asked, kept) in [(0, 0), (5, 10), (10, 10), (600, 600), (9999, 3600)] {
            assert_eq!(auto_fetch_seconds(f64::from(asked)), kept, "{asked}");
        }
    }

    #[test]
    fn a_priority_list_of_the_wrong_shape_is_dropped_and_the_file_kept() {
        assert!(Settings::default().priority_branches.is_empty());
        let dir = tempfile::tempdir().unwrap();
        for value in [r#""x""#, "[1,2]", r#"{"/r":"main"}"#, "null", "3"] {
            std::fs::write(
                dir.path().join(FILE),
                format!(r#"{{"theme": "Dark", "priority_branches": {value}}}"#),
            )
            .unwrap();
            let s = load(dir.path());
            assert_eq!(s.theme, Theme::Dark, "{value}");
            assert!(s.priority_branches.is_empty(), "{value}");
            assert!(!dir.path().join("settings.json.bad").exists(), "{value}");
        }
        // A key of the wrong shape is dropped; the others are kept.
        std::fs::write(
            dir.path().join(FILE),
            r#"{"priority_branches": {"/r": "main", "/s": ["main"]}}"#,
        )
        .unwrap();
        assert_eq!(
            load(dir.path()).priority_branches,
            BTreeMap::from([("/s".to_string(), vec!["main".to_string()])])
        );
    }

    #[test]
    fn priority_names_are_cleaned_on_reading() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            r#"{"priority_branches": {"/r": ["main", "", "-x", "a..b", "main", "release/*", "a..*", "*a*a*a*a*a*a*a*a*a", "release/*", "develop", 7], "/e": ["", 1]}}"#,
        )
        .unwrap();
        assert_eq!(
            load(dir.path()).priority_branches,
            BTreeMap::from([(
                "/r".to_string(),
                vec![
                    "main".to_string(),
                    "release/*".to_string(),
                    "develop".to_string()
                ]
            )]),
            "a key whose list ends empty is dropped"
        );
        let twenty: Vec<String> = (0..20).map(|i| format!("b{i}")).collect();
        std::fs::write(
            dir.path().join(FILE),
            serde_json::json!({ "priority_branches": { "/r": twenty } }).to_string(),
        )
        .unwrap();
        assert_eq!(
            load(dir.path()).priority_branches["/r"],
            twenty[..MAX_PRIORITY_BRANCHES]
        );
        assert_eq!(MAX_PRIORITY_BRANCHES, 16);
    }

    #[test]
    fn a_change_of_the_priority_list_is_saved_with_sync() {
        let saved = Settings::default();
        let next = Settings {
            priority_branches: BTreeMap::from([("/r".to_string(), vec!["main".to_string()])]),
            ..saved.clone()
        };
        assert!(needs_sync(&saved, &next));
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &next, true).unwrap();
        assert_eq!(load(dir.path()), next);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_an_error_and_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, br#"{"theme": "Dark"}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let read = read(dir.path());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            read.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"theme": "Dark"}"#);
        assert!(!dir.path().join("settings.json.bad").exists());
        // A missing file is no error.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(super::read(dir.path()).unwrap(), Settings::default());
    }

    #[test]
    fn settings_survive_a_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"{ not json").unwrap();
        assert_eq!(load(dir.path()), Settings::default());
        assert_eq!(
            std::fs::read(dir.path().join("settings.json.bad")).unwrap(),
            b"{ not json"
        );
        assert!(!dir.path().join(FILE).exists());
    }

    #[test]
    fn settings_write_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let big = |n: usize| Settings {
            recent: (0..2000).map(|i| format!("/repo/{n}/{i}")).collect(),
            ..Settings::default()
        };
        save(&path, &big(0), true).unwrap();

        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = {
            let (path, stop) = (path.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut reads = 0;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let text = std::fs::read_to_string(path.join(FILE)).unwrap();
                    let parsed: Settings = serde_json::from_str(&text)
                        .unwrap_or_else(|e| panic!("partial file observed: {e}"));
                    assert_eq!(parsed.recent.len(), 2000);
                    reads += 1;
                }
                reads
            })
        };
        for n in 1..200 {
            save(&path, &big(n), true).unwrap();
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);

        let names: Vec<_> = std::fs::read_dir(&path)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![FILE.to_string()],
            "no temporary file left behind"
        );
    }

    /// The names in `dir`, sorted.
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_at_the_old_temporary_name_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let victim = elsewhere.path().join("victim");
        std::fs::write(&victim, b"keep me").unwrap();
        let link = dir.path().join("settings.json.tmp");
        std::os::unix::fs::symlink(&victim, &link).unwrap();

        let s = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        save(dir.path(), &s, true).unwrap();

        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        let saved = dir.path().join(FILE).symlink_metadata().unwrap();
        assert!(saved.file_type().is_file(), "settings.json is a plain file");
        assert_eq!(load(dir.path()), s);
        assert_eq!(names_in(dir.path()), [FILE, "settings.json.tmp"]);
    }

    #[test]
    fn a_failed_save_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        // A rename over a folder that is not empty fails after the file was written.
        std::fs::create_dir(dir.path().join(FILE)).unwrap();
        std::fs::write(dir.path().join(FILE).join("inside"), b"x").unwrap();
        let e = save(dir.path(), &Settings::default(), true).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Io);
        assert_eq!(
            e.message,
            format!(
                "Could not save settings to {}.",
                dir.path().join(FILE).display()
            )
        );
        assert_eq!(names_in(dir.path()), [FILE]);
        assert_eq!(names_in(&dir.path().join(FILE)), ["inside"]);
    }

    /// `settings.json` itself a symbolic link: a read follows it (the link's target is
    /// read), and a save replaces the link with a plain file (a rename replaces the name,
    /// not what it points to), so the target keeps what it held.
    #[cfg(unix)]
    #[test]
    fn a_settings_file_that_is_a_symbolic_link_is_read_through_and_replaced_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let target = elsewhere.path().join("real.json");
        std::fs::write(&target, br#"{"theme": "Light"}"#).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join(FILE)).unwrap();

        assert_eq!(load(dir.path()).theme, Theme::Light);

        let s = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        save(dir.path(), &s, true).unwrap();
        let saved = dir.path().join(FILE).symlink_metadata().unwrap();
        assert!(saved.file_type().is_file(), "the link is replaced");
        assert_eq!(load(dir.path()), s);
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"theme": "Light"}"#);
        assert_eq!(names_in(dir.path()), [FILE]);
    }

    /// Sets the last-modified time of the file at `path` to `ago` before now.
    fn modified_ago(path: &Path, ago: std::time::Duration) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(std::time::SystemTime::now() - ago)
            .unwrap();
    }

    #[test]
    fn reading_removes_old_leftover_temporary_files_only() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let elsewhere = tempfile::tempdir().unwrap();
        let hours = std::time::Duration::from_secs(2 * 3600);
        let old = ".perseus-0123456789ab.tmp";
        let fresh = ".perseus-ba9876543210.tmp";
        for name in [old, fresh] {
            std::fs::write(dir.path().join(name), b"{").unwrap();
        }
        modified_ago(&dir.path().join(old), hours);
        // Not the pattern `create_temp` makes: kept however old. (Capital hex digits are
        // checked by `is_leftover_name`'s own test: this volume may not tell the case apart.)
        let others = [
            ".perseus-0123456789gh.tmp",
            ".perseus-0123456789a.tmp",
            ".perseus-0123456789abc.tmp",
            "perseus-0123456789ab.tmp",
            ".perseus-0123456789ab.tmp.bak",
            "settings.json.tmp",
            "notes.txt",
        ];
        for name in others {
            std::fs::write(dir.path().join(name), b"x").unwrap();
            modified_ago(&dir.path().join(name), hours);
        }
        // A link with a matching name, to an old file: neither followed nor removed. (Unix
        // only: making a link on Windows needs a privilege a test cannot count on.)
        #[cfg(unix)]
        let (target, link) = {
            let target = elsewhere.path().join("target");
            std::fs::write(&target, b"keep me").unwrap();
            modified_ago(&target, hours);
            let link = ".perseus-aaaaaaaaaaaa.tmp";
            std::os::unix::fs::symlink(&target, dir.path().join(link)).unwrap();
            (target, link)
        };

        assert_eq!(read(dir.path()).unwrap(), Settings::default());

        let mut kept: Vec<&str> = [fresh].into_iter().chain(others).collect();
        #[cfg(unix)]
        kept.push(link);
        kept.sort();
        assert_eq!(names_in(dir.path()), kept);
        #[cfg(unix)]
        {
            assert_eq!(std::fs::read(&target).unwrap(), b"keep me");
            assert!(
                dir.path()
                    .join(link)
                    .symlink_metadata()
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }
    }

    #[test]
    fn a_leftover_name_is_exactly_the_one_create_temp_makes() {
        assert!(is_leftover_name(".perseus-0123456789ab.tmp"));
        for name in [
            ".perseus-0123456789AB.tmp",
            ".perseus-0123456789gh.tmp",
            ".perseus-0123456789a.tmp",
            ".perseus-0123456789abc.tmp",
            ".perseus-0123456789ab.tmp.bak",
            "perseus-0123456789ab.tmp",
            ".perseus-.tmp",
            "settings.json.tmp",
        ] {
            assert!(!is_leftover_name(name), "{name}");
        }
    }

    #[test]
    fn a_settings_folder_that_cannot_be_listed_still_reads() {
        // No folder at all: nothing to list, and the read gives defaults.
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read(&dir.path().join("missing")).unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn two_saves_racing_leave_one_of_the_two_whole() {
        let dir = tempfile::tempdir().unwrap();
        // Of different lengths, so a write into the other's file shows as a torn file.
        let big = Settings {
            recent: (0..2000).map(|i| format!("/repo/big/{i}")).collect(),
            ..Settings::default()
        };
        let small = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        for round in 0..100 {
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let threads: Vec<_> = [big.clone(), small.clone()]
                .into_iter()
                .map(|s| {
                    let (path, barrier) = (dir.path().to_path_buf(), barrier.clone());
                    std::thread::spawn(move || {
                        barrier.wait();
                        save(&path, &s, false)
                    })
                })
                .collect();
            for thread in threads {
                thread
                    .join()
                    .unwrap()
                    .unwrap_or_else(|e| panic!("round {round}: {e:?}"));
            }
            let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
            let parsed: Settings = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("round {round}: torn file: {e}"));
            assert!(parsed == big || parsed == small, "round {round}");
            assert_eq!(names_in(dir.path()), [FILE], "round {round}");
        }
    }
}

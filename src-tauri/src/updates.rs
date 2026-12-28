//! Updates of GitPerseus itself, from the project's GitHub releases: `plugins.updater` in
//! `tauri.conf.json` names the release's `latest.json` and the public key that every
//! package's signature is checked against before it is installed.
//!
//! The interface asks [`update_check`] at start and every few hours. What it does with a
//! newer version depends on the person's answer to the first start's question
//! (`auto_update` in the settings): when updates install automatically it downloads the
//! package ([`update_download`]), which is then installed when the app quits
//! ([`install_at_exit`]); otherwise it reminds the person, who can install it at once
//! ([`update_install`]). Either way [`update_install`] installs now and starts the new
//! version.
//!
//! A debug build and a measurement run never look for updates: [`update_check`] answers
//! that there is none.
//!
//! On Windows the plugin starts the NSIS installer and ends the process itself
//! (`std::process::exit`), without the app's exit event: the updater is built with
//! [`crate::shut_down`] to run first. On macOS the new app bundle replaces the old one in
//! place and the app restarts through its exit event.

use std::sync::{Mutex, PoisonError};

use perseus_core::{CoreError, ErrorKind};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::measure::MeasureState;
use crate::state::AppState;

/// A newer version of GitPerseus than the one running, as its release announces it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct UpdateFound {
    /// The new version, as `1.2.3`.
    pub version: String,
    /// The version running.
    pub current_version: String,
    /// The release's notes, when it has any; plain text.
    pub notes: Option<String>,
}

/// The update found last, and its package once downloaded; managed by the app.
#[derive(Default)]
pub struct Updates(Mutex<Option<Pending>>);

/// An update found, and its package once downloaded (its signature already checked).
struct Pending {
    /// What the check found, which also installs it.
    update: Update,
    /// The package, once downloaded.
    bytes: Option<Vec<u8>>,
}

impl Updates {
    /// The pending update, under its lock.
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Pending>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An update failure as the interface shows it: `what` went wrong, and the plugin's reason.
fn failed(what: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError::new(ErrorKind::Io, format!("{what}: {e}"))
}

/// Whether this run looks for updates: not a debug build, and not a measurement run.
fn checks(app: &AppHandle) -> bool {
    let measuring = app
        .try_state::<MeasureState>()
        .is_some_and(|m| m.0.is_some());
    !cfg!(debug_assertions) && !measuring
}

/// Asks the release for a newer version than the one running; `None` when there is none
/// (or when this run never looks, see the module's comment). A version found is kept for
/// [`update_download`] and [`update_install`]; a package already downloaded for the same
/// version is kept with it.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Option<UpdateFound>, CoreError> {
    if !checks(&app) {
        return Ok(None);
    }
    let handle = app.clone();
    let updater = app
        .updater_builder()
        .on_before_exit(move || {
            crate::crash_log::note_exit("the updater ends the process to install");
            crate::shut_down(&handle);
        })
        .build()
        .map_err(|e| failed("Could not look for a new version of GitPerseus", e))?;
    let Some(update) = updater
        .check()
        .await
        .map_err(|e| failed("Could not look for a new version of GitPerseus", e))?
    else {
        return Ok(None);
    };
    let found = UpdateFound {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: update.body.clone().filter(|notes| !notes.trim().is_empty()),
    };
    let updates = app.state::<Updates>();
    let mut pending = updates.lock();
    if pending
        .as_ref()
        .is_none_or(|p| p.update.version != update.version)
    {
        *pending = Some(Pending {
            update,
            bytes: None,
        });
    }
    Ok(Some(found))
}

/// Downloads the update found last, checks its signature and keeps it, to be installed
/// when the app quits (when updates install automatically) or by [`update_install`].
/// Refused when no update was found.
#[tauri::command]
pub async fn update_download(app: AppHandle) -> Result<(), CoreError> {
    let update = {
        let updates = app.state::<Updates>();
        let pending = updates.lock();
        match pending.as_ref() {
            Some(p) if p.bytes.is_some() => return Ok(()),
            Some(p) => p.update.clone(),
            None => {
                return Err(CoreError::new(
                    ErrorKind::Internal,
                    "No new version of GitPerseus was found to download.",
                ));
            }
        }
    };
    let bytes = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|e| failed("Could not download the new version of GitPerseus", e))?;
    let updates = app.state::<Updates>();
    let mut pending = updates.lock();
    if let Some(p) = pending.as_mut()
        && p.update.version == update.version
    {
        p.bytes = Some(bytes);
    }
    Ok(())
}

/// Installs the update found last now (downloading it first when needed) and starts the
/// new version: on Windows the installer ends the app and starts it again when done; on
/// macOS the app restarts once the new bundle is in place. Refused when no update was
/// found; a failure leaves the running version as it was.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), CoreError> {
    update_download(app.clone()).await?;
    let taken = app.state::<Updates>().lock().take();
    let Some(Pending {
        update,
        bytes: Some(bytes),
    }) = taken
    else {
        return Err(CoreError::new(
            ErrorKind::Internal,
            "The new version of GitPerseus was not downloaded.",
        ));
    };
    if let Err(e) = update.clone().restart_after_install(true).install(&bytes) {
        // Kept, so a second press does not download it again.
        *app.state::<Updates>().lock() = Some(Pending {
            update,
            bytes: Some(bytes),
        });
        return Err(failed("Could not install the new version of GitPerseus", e));
    }
    // A deliberate end: Tauri may restart without the exit event.
    crate::crash_log::note_exit("restart after installing an update");
    crate::crash_log::end_session();
    app.restart();
}

/// At the app's exit: installs an update already downloaded when updates install
/// automatically, without starting the app again. On Windows the installer then runs as
/// the process ends. A failure is only logged; the next start finds the update again.
pub fn install_at_exit(app: &AppHandle) {
    let automatic = app
        .try_state::<AppState>()
        .is_some_and(|state| state.auto_update() == Some(true));
    if !automatic {
        return;
    }
    let Some(updates) = app.try_state::<Updates>() else {
        return;
    };
    let Some(Pending {
        update,
        bytes: Some(bytes),
    }) = updates.lock().take()
    else {
        return;
    };
    if let Err(e) = update.restart_after_install(false).install(&bytes) {
        eprintln!("perseus: could not install the new version at exit: {e}");
    }
}

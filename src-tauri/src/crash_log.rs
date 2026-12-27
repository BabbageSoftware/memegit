//! The crash log: why the app's last run ended, when it did not end by quitting. One file,
//! `crash.log`, in the app's local data folder ([`memegit_core::platform::app_local_data_dir`],
//! the folder Tauri's `app_local_data_dir()` gives), with three kinds of record, each
//! starting `[<UTC time>] <kind>:`:
//!
//! - `panic`: a Rust panic on any thread, with the app's version, the system, the thread,
//!   where it happened, its message (redacted as the operation log redacts, on one line,
//!   capped) and a backtrace (capped). Written by a panic hook [`install`]ed first thing in
//!   `run`, which then calls the hook it replaced (so the panic is still printed).
//! - `native crash` (Windows only): an exception nothing handled, such as an access
//!   violation, which a panic hook never sees (`platform::record_native_crashes`).
//! - `unclean end`: a run that left its session marker behind. Each run writes a marker,
//!   `session-<pid>.running`, at start ([`begin_session`]) and removes it on every clean way
//!   out ([`end_session`]); the next start finds a marker whose process is gone and says so.
//!   With no other record next to it, the process was ended from outside or by the system.
//!   A marker is per process (nothing stops a second instance), and one whose process is
//!   still alive belongs to a running instance and is left alone.
//!
//! The log stays on this machine: nothing reads it back or sends it anywhere. It holds no
//! secret: no environment, command line or file content is written, and a panic's message,
//! the one free text, goes through [`memegit_core::oplog::redact_anywhere`] first. Over
//! [`MAX_LOG_BYTES`] at start it becomes `crash.prev.log` (one generation) and a new log
//! starts.

use std::backtrace::Backtrace;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

/// The crash log's name in the local data folder.
pub const FILE_NAME: &str = "crash.log";

/// The previous log's name, once the log grew past [`MAX_LOG_BYTES`].
pub const PREV_FILE_NAME: &str = "crash.prev.log";

/// The size past which the log is set aside at start.
pub const MAX_LOG_BYTES: u64 = 256 * 1024;

/// The most characters of a panic's message kept.
pub const MAX_MESSAGE_CHARS: usize = 2_000;

/// The most bytes of a panic's backtrace kept.
pub const MAX_BACKTRACE_BYTES: usize = 16 * 1024;

/// What a session marker's name starts with; the process id follows.
const MARKER_PREFIX: &str = "session-";

/// What a session marker's name ends with.
const MARKER_SUFFIX: &str = ".running";

/// The app's version, as built.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A panic hook, as `std::panic` holds it.
type PanicHook = dyn Fn(&std::panic::PanicHookInfo<'_>) + Sync + Send + 'static;

/// The local data folder, once [`install`] made sure it exists.
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// This run's session marker, once [`begin_session`] wrote it.
static MARKER: OnceLock<PathBuf> = OnceLock::new();

/// Installs the panic hook that writes to the crash log, then makes sure the local data
/// folder exists, sets an oversized log aside and, on Windows, starts recording native
/// crashes. The first thing `run` does; does nothing when the folder is not known. Every
/// failure is ignored: the app runs without a crash log rather than not at all.
pub fn install() {
    let Some(dir) = memegit_core::platform::app_local_data_dir() else {
        return;
    };
    chain_hook(dir.join(FILE_NAME));
    // Created as the app already creates it (the settings writer, Windows' hooks folder);
    // the log holds no secret.
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    rotate(&dir);
    // Opened now: a crashed process must not open files. Not on Unix, where nothing would
    // write to it.
    #[cfg(windows)]
    if let Ok(file) = open_append(&dir.join(FILE_NAME)) {
        memegit_core::platform::record_native_crashes(file);
    }
    let _ = DIR.set(dir);
}

/// Reports a session left behind by a run that did not end cleanly, then writes this
/// run's marker ([`begin_session_in`]). Does nothing before [`install`] found the folder,
/// or a second time.
pub fn begin_session() {
    let Some(dir) = DIR.get() else {
        return;
    };
    if MARKER.get().is_some() {
        return;
    }
    let marker = begin_session_in(
        dir,
        std::process::id(),
        SystemTime::now(),
        &memegit_core::platform::process_alive,
    );
    let _ = MARKER.set(marker);
}

/// Removes this run's session marker: the run ends cleanly. Called on every deliberate way
/// out (the app's exit event, the Windows updater's exit, measurement mode's exit, the
/// restart after an update); a second call finds nothing left.
pub fn end_session() {
    if let Some(marker) = MARKER.get() {
        let _ = std::fs::remove_file(marker);
    }
}

/// Sets a panic hook that appends a record to `log` and then calls the hook it replaced;
/// returns that hook (the tests put it back).
fn chain_hook(log: PathBuf) -> Arc<PanicHook> {
    let previous: Arc<PanicHook> = Arc::from(std::panic::take_hook());
    let next = previous.clone();
    std::panic::set_hook(Box::new(move |info| {
        append(&log, &record_of(info));
        next(info);
    }));
    previous
}

/// The crash log's record of the panic `info` on this thread, now.
fn record_of(info: &std::panic::PanicHookInfo<'_>) -> String {
    let thread = std::thread::current();
    let name: String = match thread.name() {
        Some(name) => format!("'{name}'"),
        None => format!("{:?}", thread.id()),
    };
    let location: String = info
        .location()
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_else(|| "unknown".to_string());
    let message: &str = info.payload_as_str().unwrap_or("non-string panic payload");
    let backtrace: String = Backtrace::force_capture().to_string();
    panic_record(
        SystemTime::now(),
        std::process::id(),
        &name,
        &location,
        message,
        &backtrace,
    )
}

/// A panic's record: a heading line (time, version, system, process, thread), where it
/// happened, its message ([`message_line`]) and its backtrace (capped at
/// [`MAX_BACKTRACE_BYTES`], indented).
fn panic_record(
    time: SystemTime,
    pid: u32,
    thread: &str,
    location: &str,
    message: &str,
    backtrace: &str,
) -> String {
    let (os, arch) = (memegit_core::platform::OS_NAME, std::env::consts::ARCH);
    let mut out = format!(
        "[{}] panic: memegit {VERSION}, {os} {arch}, pid {pid}, thread {thread}\n",
        utc_time(time)
    );
    out.push_str(&format!("  at: {}\n", one_line(location)));
    out.push_str(&format!("  message: {}\n", message_line(message)));
    out.push_str("  backtrace:\n");
    let cut = backtrace.len() > MAX_BACKTRACE_BYTES;
    let kept = &backtrace[..floor_char_boundary(backtrace, MAX_BACKTRACE_BYTES)];
    for line in kept.lines() {
        out.push_str("    ");
        out.push_str(&one_line(line));
        out.push('\n');
    }
    if cut {
        out.push_str("    … (the rest of the backtrace is left out)\n");
    }
    out
}

/// A panic's message as the log keeps it: redacted as the operation log redacts (secrets
/// registered by any log, then URL credentials), on one line, cut to
/// [`MAX_MESSAGE_CHARS`] characters (with `…` when cut). Redacted before it is cut, so a
/// cut never splits a secret into pieces that no longer match.
fn message_line(message: &str) -> String {
    let redacted: String = memegit_core::oplog::redact_anywhere(message);
    let flat: String = one_line(&redacted);
    match flat.char_indices().nth(MAX_MESSAGE_CHARS) {
        Some((at, _)) => format!("{}…", &flat[..at]),
        None => flat,
    }
}

/// `text` with every control character (line breaks and tabs among them) replaced by a
/// space.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The largest index at most `at` that starts a character of `text`.
fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut i = at.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Appends `record` to the file at `path`, creating it; every failure is ignored. Opened,
/// written and closed per record: no lock or handle is shared with the rest of the app.
fn append(path: &Path, record: &str) {
    if let Ok(mut file) = open_append(path) {
        let _ = file.write_all(record.as_bytes());
    }
}

/// The file at `path`, opened for appending (created when missing).
fn open_append(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// Sets the log in `dir` aside as [`PREV_FILE_NAME`] (replacing an older one) when it is
/// over [`MAX_LOG_BYTES`]; the next record starts a new log.
fn rotate(dir: &Path) {
    let log = dir.join(FILE_NAME);
    if std::fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&log, dir.join(PREV_FILE_NAME));
    }
}

/// The work of [`begin_session`] in `dir`, for the process `pid` starting at `now`, with
/// `alive` telling whether a process still runs: each marker of another process that is
/// not alive (and one of `pid` itself, left by an ended process that had the same id)
/// becomes one `unclean end` record in the log and is removed; then this run's marker is
/// written. Returns the marker's path.
fn begin_session_in(dir: &Path, pid: u32, now: SystemTime, alive: &dyn Fn(u32) -> bool) -> PathBuf {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(owner) = name.to_str().and_then(marker_pid) else {
                continue;
            };
            if owner != pid && alive(owner) {
                continue;
            }
            let text: String = std::fs::read_to_string(entry.path()).unwrap_or_default();
            append(&dir.join(FILE_NAME), &unclean_record(now, owner, &text));
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let marker = dir.join(format!("{MARKER_PREFIX}{pid}{MARKER_SUFFIX}"));
    let text = format!("started={}\nversion={VERSION}\npid={pid}\n", utc_time(now));
    let _ = std::fs::write(&marker, text);
    marker
}

/// The process id in a session marker's file name; `None` for any other name.
fn marker_pid(name: &str) -> Option<u32> {
    name.strip_prefix(MARKER_PREFIX)?
        .strip_suffix(MARKER_SUFFIX)?
        .parse()
        .ok()
}

/// The record of a session that ended without a clean exit, found at `now`: the process
/// `pid` (from the marker's name) and what its marker `text` says (`started=`,
/// `version=`, one per line); `unknown` for what it does not say.
fn unclean_record(now: SystemTime, pid: u32, text: &str) -> String {
    let field = |key: &str| -> String {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(one_line)
            .unwrap_or_else(|| "unknown".to_string())
    };
    format!(
        "[{}] unclean end: the previous session (started {}, version {}, pid {pid}) ended \
         without a clean exit\n",
        utc_time(now),
        field("started"),
        field("version"),
    )
}

/// `time` in UTC as RFC 3339, to the second (`2026-12-27T10:00:00Z`); a time before 1970
/// is written as 1970's first second.
fn utc_time(time: SystemTime) -> String {
    let secs: u64 = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_date(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The date `days` days after 1970-01-01, in the proleptic Gregorian calendar: year, month
/// (1 to 12) and day (1 to 31). Howard Hinnant's `civil_from_days`, for days on or after
/// the epoch.
fn civil_date(days: u64) -> (u64, u64, u64) {
    // Counted from 0000-03-01, so a leap day ends its year.
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A time `secs` seconds after the epoch.
    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// Times are UTC RFC 3339, leap days and the turn of a century included.
    #[test]
    fn times_are_utc_rfc_3339() {
        assert_eq!(utc_time(at(0)), "1970-01-01T00:00:00Z");
        assert_eq!(utc_time(at(951_782_400)), "2000-02-29T00:00:00Z");
        assert_eq!(utc_time(at(1_798_329_600 + 3_723)), "2026-12-27T01:02:03Z");
        assert_eq!(utc_time(at(4_102_444_799)), "2099-12-31T23:59:59Z");
        assert_eq!(
            utc_time(SystemTime::UNIX_EPOCH - Duration::from_secs(5)),
            "1970-01-01T00:00:00Z"
        );
    }

    /// A message holding a URL's password and a token in its query loses both (the
    /// operation log's redaction, `oplog`'s `strips_credentials_from_urls` cases), and its
    /// line breaks and tabs.
    #[test]
    fn a_message_is_redacted_and_on_one_line() {
        let message = "fatal: could not read https://u:pa55word@github.com/a.git\n\
                       fatal: repository 'https://host/app.git?private_token=s3cret' not found\t!";
        let line = message_line(message);
        assert!(!line.contains("pa55word"), "{line}");
        assert!(!line.contains("s3cret"), "{line}");
        assert!(!line.contains(['\n', '\r', '\t']), "{line}");
        assert_eq!(
            line,
            "fatal: could not read https://[…]@github.com/a.git \
             fatal: repository 'https://host/app.git' not found !"
        );
    }

    /// A long message is cut to the cap, counted in characters, with a mark.
    #[test]
    fn a_long_message_is_capped() {
        let long = "é".repeat(MAX_MESSAGE_CHARS + 500);
        let line = message_line(&long);
        assert_eq!(line.chars().count(), MAX_MESSAGE_CHARS + 1);
        assert!(line.ends_with('…'));
        let short = "x".repeat(MAX_MESSAGE_CHARS);
        assert_eq!(message_line(&short), short);
    }

    /// The record names the time, version, system, process, thread and place, keeps the
    /// message on one line, and caps the backtrace.
    #[test]
    fn a_panic_record_holds_every_fact() {
        let backtrace = "   0: f\n             at src/x.rs:1:2\n".repeat(2_000);
        let record = panic_record(
            at(1_798_329_600),
            42,
            "'main'",
            "src/lib.rs:10:5",
            "boom\nsecond line",
            &backtrace,
        );
        let heading = format!(
            "[2026-12-27T00:00:00Z] panic: memegit {VERSION}, {} {}, pid 42, thread 'main'\n",
            memegit_core::platform::OS_NAME,
            std::env::consts::ARCH
        );
        assert!(record.starts_with(&heading), "{record}");
        assert!(record.contains("\n  at: src/lib.rs:10:5\n"));
        assert!(record.contains("\n  message: boom second line\n"));
        assert!(record.contains("\n  backtrace:\n       0: f\n"));
        assert!(record.ends_with("    … (the rest of the backtrace is left out)\n"));
        assert!(
            record.len() < MAX_BACKTRACE_BYTES + 4_096,
            "{}",
            record.len()
        );
    }

    /// The hook writes a record when a thread panics, then the hook it replaced runs; the
    /// test's own hook is put back after.
    #[test]
    fn a_thread_that_panics_leaves_a_record() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join(FILE_NAME);
        let previous = chain_hook(log.clone());
        let joined = std::thread::Builder::new()
            .name("crash-log-test".into())
            .spawn(|| panic!("crash-log test at https://u:hunter2pw@host/x"))
            .unwrap()
            .join();
        std::panic::set_hook(Box::new(move |info| previous(info)));
        assert!(joined.is_err());
        let text = std::fs::read_to_string(&log).unwrap();
        // Another test's panic may land here too while the hook is set: find this one.
        let record = text
            .split("\n[")
            .find(|r| r.contains("thread 'crash-log-test'"))
            .unwrap_or_else(|| panic!("no record: {text}"));
        assert!(record.contains("] panic: memegit "), "{record}");
        assert!(record.contains("crash_log.rs:"), "{record}");
        assert!(
            record.contains("  message: crash-log test at https://[…]@host/x\n"),
            "{record}"
        );
        assert!(!text.contains("hunter2pw"));
        assert!(record.contains("  backtrace:\n"));
    }

    /// Over the limit, the log becomes the previous log (replacing an older one); at the
    /// limit it stays.
    #[test]
    fn an_oversized_log_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let (log, prev) = (dir.path().join(FILE_NAME), dir.path().join(PREV_FILE_NAME));
        std::fs::write(&log, vec![b'a'; MAX_LOG_BYTES as usize]).unwrap();
        rotate(dir.path());
        assert!(log.exists() && !prev.exists());
        std::fs::write(&prev, b"older").unwrap();
        std::fs::write(&log, vec![b'b'; MAX_LOG_BYTES as usize + 1]).unwrap();
        rotate(dir.path());
        assert!(!log.exists());
        assert_eq!(std::fs::metadata(&prev).unwrap().len(), MAX_LOG_BYTES + 1);
        rotate(dir.path());
        assert!(prev.exists());
    }

    /// A marker whose process is gone becomes one record and is removed; the new run's
    /// marker is written.
    #[test]
    fn a_stale_marker_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = begin_session_in(dir.path(), 999_999, at(1_798_329_600), &|_| false);
        assert!(first.ends_with("session-999999.running"));
        let second = begin_session_in(dir.path(), 1_234, at(1_798_333_200), &|_| false);
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(
            text,
            format!(
                "[2026-12-27T01:00:00Z] unclean end: the previous session (started \
                 2026-12-27T00:00:00Z, version {VERSION}, pid 999999) ended without a clean \
                 exit\n"
            )
        );
        assert!(!first.exists() && second.exists());
        begin_session_in(dir.path(), 1_235, at(1_798_333_201), &|_| false);
        let again = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(again.lines().count(), 2, "{again}");
        assert!(again.contains("pid 1234)"));
    }

    /// A run that ended cleanly leaves no marker, so the next start writes nothing.
    #[test]
    fn a_clean_end_leaves_no_record() {
        let dir = tempfile::tempdir().unwrap();
        let marker = begin_session_in(dir.path(), 5, at(0), &|_| false);
        std::fs::remove_file(&marker).unwrap();
        begin_session_in(dir.path(), 6, at(1), &|_| false);
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    /// A marker of a process still running is another instance's: left alone, no record.
    #[test]
    fn a_live_instance_marker_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let other = begin_session_in(dir.path(), 7, at(0), &|_| false);
        let own = begin_session_in(dir.path(), 8, at(1), &|pid| pid == 7);
        assert!(other.exists() && own.exists());
        assert!(!dir.path().join(FILE_NAME).exists());
        // A marker with this run's own id was left by an ended process: reported.
        std::fs::write(dir.path().join("session-9.running"), "started=x\n").unwrap();
        begin_session_in(dir.path(), 9, at(2), &|_| true);
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(
            text.contains("(started x, version unknown, pid 9)"),
            "{text}"
        );
        assert!(dir.path().join("session-9.running").exists());
    }

    /// Only a marker's own name pattern is read as one.
    #[test]
    fn marker_names_are_read_strictly() {
        assert_eq!(marker_pid("session-42.running"), Some(42));
        for name in [
            "session-.running",
            "session-4x.running",
            "crash.log",
            "session-42",
        ] {
            assert_eq!(marker_pid(name), None, "{name}");
        }
    }

    /// The folder found without Tauri is the one Tauri resolves as `app_local_data_dir`
    /// (the `dirs` crate's local data folder, joined with the identifier in
    /// `tauri.conf.json`), which the app passes to `AppState::with_local_data_dir`. Only
    /// paths are compared; nothing is read or written there.
    #[test]
    fn the_folder_is_tauris_local_data_folder() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let identifier = conf["identifier"].as_str().unwrap();
        let tauri = dirs::data_local_dir().map(|dir| dir.join(identifier));
        assert!(tauri.is_some());
        assert_eq!(memegit_core::platform::app_local_data_dir(), tauri);
    }
}

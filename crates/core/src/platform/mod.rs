//! Everything that differs between operating systems lives under this module.
//!
//! This file holds the portable part and the public API: locating Git, reading the login
//! shell's environment, ending shells (the probe's and the terminal's) and `git` children
//! (one exit hook ends what is left of both), and the credential-prompt transport. It picks
//! the system's module once, as `os`, and every wrapper here calls `os::…`:
//!
//! - `unix.rs` is shared by every Unix: how to tell a file is executable, how children are
//!   grouped and ended, the terminal's descriptors, the prompt socket, private files and
//!   folders, random bytes;
//! - `macos.rs` re-exports those and adds what only macOS has: Git's install locations, the
//!   default shell, the process start time, the process list and its file calls;
//! - `linux.rs` and `windows/` are stubs that stop the build until their streams port them;
//!   each lists the items it must supply;
//! - `github/` what the GitHub sign-in needs of the system (the secret store, the browser,
//!   the clipboard, `ssh-keygen`).
//!
//! A missing item is a compile error on that system alone, so the contract checks itself.

use std::collections::HashMap;
// Only `probe_shell` (Unix) calls a `Read` method through the import; the call in
// `impl std::io::Read for PromptStream` resolves through the trait being implemented.
#[cfg(unix)]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(unix)]
use std::sync::mpsc;
use std::time::Duration;
#[cfg(unix)]
use std::time::SystemTime;

use crate::{CoreError, ErrorKind, Result};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as os;
// Windows' path and name rules are text work alone: compiled into the tests on every system,
// so their tables run here too (on Windows they are `windows::rules`).
#[cfg(all(test, not(windows)))]
#[path = "windows/rules.rs"]
mod windows_rules;
// The line a native crash writes on Windows is built without the system: its tests run
// here too (on Windows it is `windows::crash_line`).
#[cfg(all(test, not(windows)))]
#[path = "windows/crash_line.rs"]
mod windows_crash_line;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
compile_error!("GitPerseus builds for macOS, Linux and Windows only.");

pub mod github;

/// The `git` executable GitPerseus runs, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitLocation {
    /// The executable's path, as found on `PATH` or in an install location.
    pub path: PathBuf,
    /// Its version, as `git --version` printed it: major, minor, patch.
    pub version: (u32, u32, u32),
}

/// The oldest Git GitPerseus supports.
pub const MIN_GIT: (u32, u32, u32) = (2, 35, 0);

/// Finds the first `git` at least [`MIN_GIT`], searching `PATH` and then the usual
/// install locations (an app started from the Dock inherits only a minimal `PATH`).
///
/// `GitMissing` when no `git` runs at all; `GitTooOld` when every one found is older.
pub fn locate_git() -> Result<GitLocation> {
    let mut too_old: Option<GitLocation> = None;
    for path in os::git_candidates() {
        if !os::is_executable(&path) {
            continue;
        }
        let Some(version) = git_version(&path) else {
            continue;
        };
        let found = GitLocation { path, version };
        if version >= MIN_GIT {
            return Ok(found);
        }
        too_old.get_or_insert(found);
    }
    let (major, minor, _) = MIN_GIT;
    match too_old {
        Some(old) => {
            let (a, b, c) = old.version;
            Err(CoreError {
                kind: ErrorKind::GitTooOld,
                message: format!(
                    "GitPerseus needs Git {major}.{minor} or newer; found {a}.{b}.{c}."
                ),
                detail: Some(old.path.display().to_string()),
                log_entry: None,
                access: None,
            })
        }
        None => Err(CoreError::new(
            ErrorKind::GitMissing,
            format!("Git was not found. GitPerseus needs Git {major}.{minor} or newer."),
        )),
    }
}

/// When the operating system created this process, so a launch time measured from it
/// includes everything before `main` (loading, linking, static initialisers).
pub fn process_start_time() -> std::time::SystemTime {
    os::process_start_time()
}

/// Opens `path` for reading without following a symlink anywhere in it and without
/// blocking, so a file or a parent folder swapped for a symlink, or a file swapped for a
/// FIFO, after it was checked cannot redirect or hang the read. `path` must contain no
/// symlink itself (a canonical working tree root qualifies). The caller checks the opened
/// file's type before reading it.
pub fn open_no_follow(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    os::open_no_follow(path)
}

/// Whether this process may write the file at `path`, as the system decides (mode bits,
/// owner and access control list alike).
pub fn writable(path: &Path) -> bool {
    os::writable(path)
}

/// Copies the extended attributes and the access control list of the open file `from` onto
/// the open file `to` (a file that replaces it), so saving a file over another keeps them.
pub fn copy_attributes(from: &std::fs::File, to: &std::fs::File) -> std::io::Result<()> {
    os::copy_attributes(from, to)
}

/// A regular file with an execute bit set; follows a symbolic link.
pub fn is_executable(path: &Path) -> bool {
    os::is_executable(path)
}

/// Turns the execute bits of the file at `path` on (for each read bit) or off. Follows no
/// symbolic link: `path` must be a regular file.
pub fn set_executable(path: &Path, on: bool) -> std::io::Result<()> {
    os::set_executable(path, on)
}

/// Creates a symbolic link at `at` whose target is `target`, as raw bytes.
pub fn make_symlink(target: &[u8], at: &Path) -> std::io::Result<()> {
    os::make_symlink(target, at)
}

/// Whether a process with id `pid` exists now (a zombie counts; so does one this user may
/// not signal). Used to tell a folder of a process that has ended from one still in use.
pub fn process_alive(pid: u32) -> bool {
    os::process_alive(pid)
}

/// The app's local data folder as Tauri's `app_local_data_dir()` resolves it for the
/// identifier `com.gitperseus.app`, found without Tauri (the crash log needs it before Tauri
/// starts): `~/Library/Application Support/com.gitperseus.app` on macOS,
/// `%LOCALAPPDATA%\com.gitperseus.app` on Windows. `None` when the home folder (macOS) or
/// `LOCALAPPDATA` (Windows) is not known. It may not exist yet.
pub fn app_local_data_dir() -> Option<PathBuf> {
    os::app_local_dir()
}

/// From now on, a native crash (an exception nothing handles, such as an access violation)
/// appends one line to `log`, a file opened for appending that stays open to the end of the
/// process, before the system's own crash handling runs. Windows only; nothing on Unix,
/// where the system keeps its own crash report (macOS: `~/Library/Logs/DiagnosticReports`)
/// and `log` is closed.
pub fn record_native_crashes(log: std::fs::File) {
    os::record_native_crashes(log);
}

/// Where the app's executable is loaded in memory, for the crash log: an address it records
/// minus this base is a place in the program, the same in every run (with the build's symbol
/// file it names a function). Windows only (`GetModuleHandleW(NULL)`); `None` on Unix.
pub fn module_base() -> Option<usize> {
    os::module_base()
}

/// What [`dir_identity`] found at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirIdentity {
    /// A real folder, with its device and inode: two paths with the same identity are
    /// one folder on disk.
    Folder(u64, u64),
    /// Not a real folder (missing, a file, a symbolic link), or it cannot be read.
    NotAFolder,
    /// This platform gives no identity for folders.
    Unsupported,
}

/// The identity of the folder at `path`, read without following a symbolic link.
pub fn dir_identity(path: &Path) -> DirIdentity {
    os::dir_identity(path)
}

/// The environment of the user's login shell (`$SHELL -ilc`), so `git` children
/// find the tools a terminal would. Fails after `timeout`, ending the shell.
#[cfg(unix)]
pub fn login_shell_env(timeout: Duration) -> Result<HashMap<String, String>> {
    login_shell_env_from(&os::user_shell(), timeout)
}

/// The environment `git` children get on Windows, which has no login shell: a GUI app's
/// environment is the user's whole environment, so it is [`process_env`], at once. Never
/// fails; `timeout` is not used.
#[cfg(windows)]
pub fn login_shell_env(_timeout: Duration) -> Result<HashMap<String, String>> {
    Ok(process_env())
}

/// [`login_shell_env`] with the shell given, so tests never run the user's own.
///
/// The shell runs `env -0` between two markers; only the text between them is read,
/// so banners and prompts printed by startup files are ignored, and values may
/// contain newlines.
///
/// The environment is returned as soon as it has been read. The shell then has
/// [`SHELL_GRACE`] to exit by itself (startup files may leave a worker it waits for);
/// its process group is ended in the background either way; see [`end_shell`].
#[cfg(unix)]
pub fn login_shell_env_from(shell: &Path, timeout: Duration) -> Result<HashMap<String, String>> {
    probe_shell(shell, timeout).env
}

/// One run of the probe: its result, and the threads it leaves running (which only
/// the tests watch).
#[cfg(unix)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the threads are watched by tests")
)]
struct ShellProbe {
    /// The environment read, or why none was.
    env: Result<HashMap<String, String>>,
    /// Ends the shell's group and says how the shell ended; `None` when the shell
    /// could not be started or no thread could be (the group was then ended at once).
    ending: Option<std::thread::JoinHandle<ShellEnd>>,
    /// Reads the shell's output; ends at the closing marker or the pipe's end.
    reader: Option<std::thread::JoinHandle<()>>,
}

/// [`login_shell_env_from`], with the threads it starts, so tests can watch them.
#[cfg(unix)]
fn probe_shell(shell: &Path, timeout: Duration) -> ShellProbe {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let marker = format!("_perseus_env_{}_{nanos}_", std::process::id());
    let script = format!("printf '%s' {marker}; command env -0; printf '%s' {marker}");
    let mut child = match os::spawn_login_shell(shell, &script) {
        Ok(child) => child,
        Err(e) => {
            let error = CoreError {
                kind: ErrorKind::Io,
                message: format!("Could not start the login shell {}.", shell.display()),
                detail: Some(e.to_string()),
                log_entry: None,
                access: None,
            };
            return ShellProbe {
                env: Err(error),
                ending: None,
                reader: None,
            };
        }
    };
    let stdout = child.stdout.take();
    let pid = child.id();
    let tree = os::Tree::adopt(pid, Spawned::Std(&child));
    let group = ShellGroup::register(pid, tree, Box::new(child), Reach::Group);
    let (tx, rx) = mpsc::channel();
    let reader = stdout.map(|mut stdout| {
        let marker = marker.clone();
        std::thread::spawn(move || {
            let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
            // Stop at the closing marker: a daemon started by a startup file may keep
            // the pipe open long after the shell has printed what we need. Otherwise
            // the pipe ends once the shell's group has been ended.
            while let Ok(n @ 1..) = stdout.read(&mut chunk) {
                buf.extend_from_slice(&chunk[..n]);
                if parse_marked_env(&buf, &marker).is_some() {
                    break;
                }
            }
            let _ = tx.send(buf);
        })
    });
    match rx.recv_timeout(timeout) {
        Ok(out) => {
            let ending = end_shell(group, SHELL_GRACE);
            let env = parse_marked_env(&out, &marker).ok_or_else(|| {
                CoreError::new(
                    ErrorKind::Io,
                    format!(
                        "The login shell {} printed no environment.",
                        shell.display()
                    ),
                )
            });
            ShellProbe {
                env,
                ending,
                reader,
            }
        }
        Err(_) => {
            let ending = end_shell(group, Duration::ZERO);
            let error = CoreError::new(
                ErrorKind::Io,
                format!(
                    "The login shell {} did not answer within {} ms.",
                    shell.display(),
                    timeout.as_millis()
                ),
            );
            ShellProbe {
                env: Err(error),
                ending,
                reader,
            }
        }
    }
}

/// How long the login shell may go on by itself once it has printed its environment.
#[cfg(unix)]
const SHELL_GRACE: Duration = Duration::from_secs(2);

/// How long the login shell's process group has between being asked to end and being ended
/// (on Unix, between `SIGTERM` and `SIGKILL`).
const SHELL_TERM_GRACE: Duration = Duration::from_secs(1);

/// How a login shell started by the probe ended. Its group is ended either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellEnd {
    /// The shell exited by itself within its grace period.
    ByItself,
    /// The shell was still running when its grace period ended, or was ended at exit.
    Ended,
}

/// Shells started by the probe or a terminal that have not been reaped yet; ended
/// when this process exits.
static SHELLS: std::sync::Mutex<Vec<std::sync::Arc<ShellGroup>>> =
    std::sync::Mutex::new(Vec::new());

/// A child that can be waited for (reaped).
trait Reap: Send {
    /// Waits for the child to exit and reaps it; after this its process id may be reused.
    fn reap(&mut self);
}

impl Reap for std::process::Child {
    fn reap(&mut self) {
        let _ = self.wait();
    }
}

impl Reap for Box<dyn portable_pty::Child + Send + Sync> {
    fn reap(&mut self) {
        let _ = self.wait();
    }
}

/// Which processes ending a shell reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// The shell's own process group, asked to end (on Unix, with `SIGTERM`): the probe's
    /// shell runs no job control, so everything it starts stays in its group. Only the
    /// probe uses it, and only Unix has the probe.
    #[cfg_attr(
        not(unix),
        allow(dead_code, reason = "only the Unix login-shell probe")
    )]
    Group,
    /// Every process group of the shell's session, asked to end as when its terminal
    /// closes (on Unix, with `SIGHUP`): an interactive shell puts each job in a group of its
    /// own, and ignores `SIGTERM`.
    Session,
}

/// A shell started by the probe or a terminal, the leader of a process group (and, for
/// a terminal, a session) of its own.
///
/// While `child` holds the shell it has not been reaped, so its process id, which is
/// also its group's (and session's) id, cannot have been given to another process: the
/// shell's processes are signalled only then, under the lock, and the shell is reaped
/// only under it, after they have been ended.
struct ShellGroup {
    /// The shell's process id, also its group's (and session's) id.
    pid: u32,
    /// The processes ending the shell reaches: its group (and session).
    tree: os::Tree,
    /// The shell while it is unreaped; `None` once reaped. Its lock is held to signal the
    /// shell's processes and to reap it.
    child: std::sync::Mutex<Option<Box<dyn Reap>>>,
    /// Which processes ending it reaches.
    reach: Reach,
    /// Set as soon as ending begins, by any path (the exit hook included): a terminal's
    /// reader then stops waiting for its consumer and drains the terminal instead.
    ending: std::sync::atomic::AtomicBool,
}

impl ShellGroup {
    /// Keeps `child` (whose process id is `pid`, and whose processes `tree` reaches)
    /// until it is reaped, ending what `reach` covers if this process exits first.
    fn register(
        pid: u32,
        tree: os::Tree,
        child: Box<dyn Reap>,
        reach: Reach,
    ) -> std::sync::Arc<ShellGroup> {
        ensure_exit_hook();
        let group = std::sync::Arc::new(ShellGroup {
            pid,
            tree,
            child: std::sync::Mutex::new(Some(child)),
            reach,
            ending: std::sync::atomic::AtomicBool::new(false),
        });
        lock(&SHELLS).push(group.clone());
        group
    }

    /// Takes the shell off the exit hook's list.
    fn unregister(self: &std::sync::Arc<Self>) {
        lock(&SHELLS).retain(|g| !std::sync::Arc::ptr_eq(g, self));
    }

    /// True once the shell has exited; it is not reaped, so its group stays the
    /// probe's. Also true when it is gone already: reaped here or, against all
    /// expectation, elsewhere (its id may then have been reused, so it is dropped and
    /// never signalled again).
    fn exited(&self) -> bool {
        Self::exited_in(self.pid, &mut lock(&self.child))
    }

    /// [`ShellGroup::exited`] without waiting for the lock: `None` while another thread
    /// holds it (ending the shell, which may wait long in `wait`).
    fn try_exited(&self) -> Option<bool> {
        let mut child = match self.child.try_lock() {
            Ok(child) => child,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        Some(Self::exited_in(self.pid, &mut child))
    }

    /// What `exited` and `try_exited` share, with the lock already held: an error from
    /// the system means the shell is gone, so `child` is dropped and never signalled.
    fn exited_in(pid: u32, child: &mut Option<Box<dyn Reap>>) -> bool {
        if child.is_none() {
            return true;
        }
        match os::child_exited(pid) {
            Ok(exited) => exited,
            Err(_) => {
                *child = None;
                true
            }
        }
    }

    /// True once the shell has been reaped; false while another thread holds it.
    fn try_reaped(&self) -> bool {
        match self.child.try_lock() {
            Ok(child) => child.is_none(),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner().is_none(),
            Err(std::sync::TryLockError::WouldBlock) => false,
        }
    }

    /// Asks the shell's processes to end (see [`Reach`]), unless it has been reaped.
    fn ask_to_end(&self) {
        let child = lock(&self.child);
        if child.is_some() {
            match self.reach {
                Reach::Group => self.tree.ask_to_end(),
                Reach::Session => self.tree.hang_up_session(),
            }
        }
    }

    /// True while a process the shell's [`Reach`] covers, other than an exited leader,
    /// is running.
    fn has_live_member(&self) -> bool {
        let child = lock(&self.child);
        child.is_some()
            && match self.reach {
                Reach::Group => self.tree.has_live_member(),
                Reach::Session => self.tree.session_has_live_member(),
            }
    }

    /// Ends every process the shell's [`Reach`] covers at once (on Unix, `SIGKILL`), then
    /// reaps the shell; nothing once it is reaped.
    fn kill_and_reap(&self) {
        self.ending.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut child = lock(&self.child);
        if let Some(mut shell) = child.take() {
            match self.reach {
                Reach::Group => self.tree.end(),
                Reach::Session => self.tree.kill_session(),
            }
            shell.reap();
        }
    }
}

/// Ends the shell's process group on a thread of its own, so the caller does not wait:
/// see [`wait_then_end`]. `None` if no thread could be started; the group is then
/// killed at once.
fn end_shell(
    group: std::sync::Arc<ShellGroup>,
    grace: Duration,
) -> Option<std::thread::JoinHandle<ShellEnd>> {
    group
        .ending
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let ender = group.clone();
    let started = std::thread::Builder::new()
        .name("perseus-shell-end".into())
        .spawn(move || {
            let end = wait_then_end(&ender, grace);
            ender.unregister();
            end
        });
    match started {
        Ok(thread) => Some(thread),
        Err(_) => {
            group.kill_and_reap();
            group.unregister();
            None
        }
    }
}

/// Waits up to `grace` for the shell to exit, without reaping it; then asks its group
/// (or session) to end, and ends it at once (on Unix, `SIGKILL`, which reaches only members
/// still running) as soon as none is running or [`SHELL_TERM_GRACE`] has passed; only then
/// reaps the shell. A worker the shell left behind when it exited is ended too, and no signal is
/// ever sent after the reap.
fn wait_then_end(group: &ShellGroup, grace: Duration) -> ShellEnd {
    let deadline = std::time::Instant::now() + grace;
    let end = loop {
        if group.exited() {
            break ShellEnd::ByItself;
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break ShellEnd::Ended;
        }
        std::thread::sleep(left.min(Duration::from_millis(25)));
    };
    group.ask_to_end();
    let deadline = std::time::Instant::now() + SHELL_TERM_GRACE;
    while group.has_live_member() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    group.kill_and_reap();
    end
}

/// Kills the group (or session) of every shell not yet reaped; run by the exit hook
/// ([`end_children_at_exit`]), so no probe or terminal outlives the app's ordinary exit.
/// Never panics (it runs inside `exit`).
///
/// Every shell is marked as ending before any is killed, so every terminal's reader
/// stops waiting for its consumer and drains its terminal at once, whatever the
/// consumer does.
///
/// Enforced: nothing here waits on a consumer, and each reader drains for at most
/// [`crate::terminal::DISCARD_LIMIT`]. Not enforced: reaping (`wait4`) has no time
/// limit. Expected: a few milliseconds per shell, since ending (`SIGKILL`) cannot be caught and
/// the only thing a killed process could wait on, its terminal output, is being read.
fn end_shells_at_exit() {
    let shells = std::mem::take(&mut *lock(&SHELLS));
    for group in &shells {
        group
            .ending
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    for group in shells {
        group.kill_and_reap();
    }
}

/// Locks `mutex`, also after a thread panicked holding it: the data stays valid.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A terminal's shell: the leader of a session (and process group) of its own, which
/// [`TermProcess::end`] ends with everything in it, and the exit hook ends if the app
/// exits first.
#[derive(Clone)]
pub struct TermProcess(std::sync::Arc<ShellGroup>);

impl TermProcess {
    /// Takes charge of `child`, started by `portable-pty` (which makes it a session
    /// leader). `None` if it has no process id.
    pub fn adopt(child: Box<dyn portable_pty::Child + Send + Sync>) -> Option<TermProcess> {
        let pid = child.process_id()?;
        let tree = os::Tree::adopt(pid, Spawned::Pty(&*child));
        Some(TermProcess(ShellGroup::register(
            pid,
            tree,
            Box::new(child),
            Reach::Session,
        )))
    }

    /// True once the shell has exited (it stays unreaped until [`TermProcess::end`]).
    /// Never waits: false while the shell is being ended. The thread ending it holds the
    /// shell while it waits for it, and a killed shell may not finish exiting until its
    /// last output has been read, so a reader must never wait for that thread.
    pub fn exited(&self) -> bool {
        self.0.try_exited().unwrap_or(false)
    }

    /// True once ending has begun, by [`TermProcess::end`] or the app's exit hook.
    pub fn ending(&self) -> bool {
        self.0.ending.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// True once the shell has been reaped (after [`TermProcess::end`]). Never waits.
    pub fn reaped(&self) -> bool {
        self.0.try_reaped()
    }

    /// Blocks until the shell has exited, without reaping it and without its lock; at
    /// once when it has been reaped already. For a thread that only waits for the exit.
    pub fn wait_exited(&self) {
        if !self.reaped() {
            let _ = os::wait_child_exited(self.0.pid);
        }
    }

    /// Ends the shell's whole session on a thread of its own, so the caller does not
    /// wait: every process in it is asked to end (on Unix, `SIGHUP` and `SIGCONT` to every
    /// process group in it), whatever still runs after [`SHELL_TERM_GRACE`] is ended (on
    /// Unix, `SIGKILL`), then the shell is reaped. On Windows, which has no hang-up signal,
    /// the shell's whole job is ended at once. Call once.
    pub fn end(&self) {
        let _ = end_shell(self.0.clone(), Duration::ZERO);
    }
}

/// Reads a terminal's output: a descriptor of its own for the master side.
pub struct PtyReader(os::PtyFd);

/// Writes a terminal's input: a descriptor of its own for the master side. Closing it
/// writes nothing (unlike `portable-pty`'s writer, which sends end-of-file, and could
/// block on a full terminal).
pub struct PtyWriter(os::PtyFd);

/// A reader for `master`'s output. Windows: it starts draining the output at once, whether
/// or not anything reads, so closing the terminal never waits on unread output.
pub fn pty_reader(master: &dyn portable_pty::MasterPty) -> std::io::Result<PtyReader> {
    os::pty_reader_fd(master).map(PtyReader)
}

/// A writer for `master`'s input. Windows: the input can be taken once per terminal.
pub fn pty_writer(master: &dyn portable_pty::MasterPty) -> std::io::Result<PtyWriter> {
    os::pty_writer_fd(master).map(PtyWriter)
}

/// After the shell has exited, how long each read of the output it left waits: zero on
/// Unix, where the kernel holds that output by the time the exit is seen; on Windows a
/// moment, since the pseudo console paints the last of it after the exit.
pub const EXIT_DRAIN_WAIT: Duration = os::EXIT_DRAIN_WAIT;

/// Drops a terminal's master side, closing the terminal: in place on Unix; on Windows on a
/// thread of its own, since closing a pseudo console can wait until its output has been
/// read, and no caller (the main thread at exit included) may wait on that.
pub fn drop_master(master: Box<dyn portable_pty::MasterPty + Send>) {
    os::drop_master(master);
}

/// Wakes a reader waiting in [`PtyReader::read_or_woken`].
pub struct PtyWaker(os::Waker);

/// What [`PtyReader::read_or_woken`] waits on beside the terminal.
pub struct PtyWake(os::Wake);

/// A waker and what it wakes.
pub fn pty_wake() -> std::io::Result<(PtyWaker, PtyWake)> {
    os::wake_pipe().map(|(read, write)| (PtyWaker(write), PtyWake(read)))
}

impl PtyWaker {
    /// Wakes the reader once (now, or at its next wait). Never blocks.
    pub fn wake(&self) {
        os::wake(&self.0);
    }
}

impl PtyReader {
    /// Waits for output with no time limit and reads it into `buf`, or returns `Ok(None)`
    /// once `wake` is woken. `Ok(Some(0))` or an error once nothing holds the terminal open
    /// any more. Never wakes on a timer.
    pub fn read_or_woken(
        &mut self,
        buf: &mut [u8],
        wake: &PtyWake,
    ) -> std::io::Result<Option<usize>> {
        self.0.read_or_woken(buf, &wake.0)
    }

    /// Waits up to `wait` for output and reads it into `buf`. `Ok(None)` if none came;
    /// `Ok(Some(0))` or an error once nothing holds the terminal open any more.
    pub fn read_within(
        &mut self,
        buf: &mut [u8],
        wait: Duration,
    ) -> std::io::Result<Option<usize>> {
        self.0.read_within(buf, wait)
    }
}

impl std::io::Write for PtyWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Reads the `KEY=VALUE` records, separated by NUL, between the first two `marker`s.
/// `None` until both markers have arrived.
#[cfg(unix)]
fn parse_marked_env(out: &[u8], marker: &str) -> Option<HashMap<String, String>> {
    let marker = marker.as_bytes();
    let start = find(out, marker)? + marker.len();
    let len = find(&out[start..], marker)?;
    Some(
        out[start..start + len]
            .split(|b| *b == 0)
            .filter_map(|record| {
                let record = String::from_utf8_lossy(record);
                let (key, value) = record.split_once('=')?;
                (!key.is_empty()).then(|| (key.to_string(), value.to_string()))
            })
            .collect(),
    )
}

/// Where `needle` first starts in `haystack`.
#[cfg(unix)]
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Starts the child as the leader of its own process group, with no terminal, so
/// [`ChildGroup`] reaches its children and grandchildren; also without a console window
/// ([`no_console`]). Windows: the child starts suspended and runs only once
/// [`ChildGroup::adopt`] has put it in its tree, so adopt it at once.
pub fn lead_own_group(cmd: &mut tokio::process::Command) {
    os::lead_own_group(cmd);
}

/// [`lead_own_group`] for a child run without the async runtime (the status read's
/// `git status`): its own process group, started without giving up `posix_spawn`; see
/// [`ChildGroup::adopt_std`]. Windows: suspended until adopted, as [`lead_own_group`].
pub fn lead_own_group_std(cmd: &mut std::process::Command) {
    os::lead_own_group_std(cmd);
}

/// How long a child's group has between being asked to end and being ended (on Unix,
/// between `SIGTERM` and `SIGKILL`): Git removes its lock files when asked to end, so a
/// cancelled command leaves none behind.
pub const CHILD_TERM_GRACE: Duration = Duration::from_millis(500);

/// A child just spawned, as `os::Tree::adopt` receives it, so each system can take what it
/// needs to reach the child's processes: Unix only its process id (given beside it), which
/// leads its group or session; Windows its handle, to put it in a job object.
#[cfg_attr(
    unix,
    allow(dead_code, reason = "Unix reaches a tree by the process id alone")
)]
enum Spawned<'a> {
    /// A child of the async runtime ([`ChildGroup::adopt`]).
    Tokio(&'a tokio::process::Child),
    /// A child started with `std` ([`ChildGroup::adopt_std`], the login-shell probe).
    Std(&'a std::process::Child),
    /// A terminal's shell, started by `portable-pty` ([`TermProcess::adopt`]).
    Pty(&'a (dyn portable_pty::Child + Send + Sync)),
}

/// Children started through [`lead_own_group`] (every `git` child of the runner) that
/// have not been reaped: their groups are ended when this process exits.
static CHILD_GROUPS: std::sync::Mutex<Vec<std::sync::Arc<ChildEntry>>> =
    std::sync::Mutex::new(Vec::new());

/// A child that leads a process group of its own ([`lead_own_group`]), registered so the
/// exit hook ends its group if this process exits first; unregistered when dropped.
///
/// The rule is the shells' rule: the group is signalled only while the child is
/// unreaped, under `unreaped`'s lock, and the child is reaped only under that lock (by
/// [`ChildGroup::wait`]), so its process id, which is also its group's id, cannot have
/// been given to another process when a signal is sent.
pub struct ChildGroup(std::sync::Arc<ChildEntry>);

/// A registered child, shared by its `ChildGroup` and the exit hook's list.
struct ChildEntry {
    /// The child's process id, also its group's id.
    pid: u32,
    /// The processes ending the child reaches: its group.
    tree: os::Tree,
    /// True until the child has been reaped.
    unreaped: std::sync::Mutex<bool>,
}

impl ChildEntry {
    /// Sends `signal` to the child's group, unless the child has been reaped.
    fn signal(&self, signal: GroupSignal) {
        let unreaped = lock(&self.unreaped);
        if *unreaped {
            match signal {
                GroupSignal::Terminate => self.tree.ask_to_end(),
                GroupSignal::Kill => self.tree.end(),
            }
        }
    }

    /// True while a process of the group, other than an exited leader, is running.
    fn has_live_member(&self) -> bool {
        *lock(&self.unreaped) && self.tree.has_live_member()
    }
}

/// The two ways a child's group is ended.
#[derive(Clone, Copy)]
enum GroupSignal {
    /// Ask to end (on Unix, `SIGTERM`): Git removes its lock files and ends.
    Terminate,
    /// End at once (on Unix, `SIGKILL`): whatever still runs.
    Kill,
}

impl ChildGroup {
    /// Registers `child`, started through [`lead_own_group`]. `None` when it has no
    /// process id (it has been reaped already).
    pub fn adopt(child: &tokio::process::Child) -> Option<ChildGroup> {
        let pid = child.id()?;
        Some(Self::register(
            pid,
            os::Tree::adopt(pid, Spawned::Tokio(child)),
        ))
    }

    /// [`ChildGroup::adopt`] for a child run without the async runtime, started through
    /// [`lead_own_group_std`]; reap it only with [`ChildGroup::wait_std`] or
    /// [`ChildGroup::end_std`].
    pub fn adopt_std(child: &std::process::Child) -> ChildGroup {
        let pid = child.id();
        Self::register(pid, os::Tree::adopt(pid, Spawned::Std(child)))
    }

    /// Registers the child `pid`, whose processes `tree` reaches, with the exit hook's
    /// list, installing the hook once.
    fn register(pid: u32, tree: os::Tree) -> ChildGroup {
        ensure_exit_hook();
        let entry = std::sync::Arc::new(ChildEntry {
            pid,
            tree,
            unreaped: std::sync::Mutex::new(true),
        });
        lock(&CHILD_GROUPS).push(entry.clone());
        ChildGroup(entry)
    }

    /// [`ChildGroup::wait`] for a child adopted with [`ChildGroup::adopt_std`]: blocks
    /// until it exits (outside the lock, so the exit hook is never held up), then reaps it
    /// under the lock.
    pub fn wait_std(
        &self,
        child: &mut std::process::Child,
    ) -> std::io::Result<std::process::ExitStatus> {
        // An error means it has been reaped already; `wait` then says so.
        let _ = os::wait_child_exited(self.0.pid);
        let mut unreaped = lock(&self.0.unreaped);
        let status = child.wait();
        *unreaped = false;
        status
    }

    /// [`ChildGroup::end`] for a child adopted with [`ChildGroup::adopt_std`], blocking.
    pub fn end_std(&self, child: &mut std::process::Child, grace: Duration) {
        self.0.signal(GroupSignal::Terminate);
        let deadline = std::time::Instant::now() + grace;
        while self.0.has_live_member() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.0.signal(GroupSignal::Kill);
        let _ = self.wait_std(child);
    }

    /// Waits for `child` (the one adopted) to exit and reaps it, under the lock that
    /// signalling takes.
    pub async fn wait(
        &self,
        child: &mut tokio::process::Child,
    ) -> std::io::Result<std::process::ExitStatus> {
        std::future::poll_fn(|cx| {
            let mut unreaped = lock(&self.0.unreaped);
            // A fresh `wait` future each time: it only polls the child's reaper, which
            // keeps its own state, and reaps (if at all) within this call.
            let wait = std::pin::pin!(child.wait());
            let polled = wait.poll(cx);
            if polled.is_ready() {
                *unreaped = false;
            }
            polled
        })
        .await
    }

    /// Waits until the child (the one adopted) has exited, without reaping it: until
    /// [`ChildGroup::wait`] reaps it, its process id stays its own, so its group can still
    /// be ended (what a hook left running in the background). Waits on a blocking thread.
    pub async fn exited(&self) {
        // The entry, and with it the tree's hold on the child, lives until the wait returns:
        // Windows gives a process id to another process only once the last handle on it has
        // closed, and the wait opens the child by its id.
        let entry = self.0.clone();
        // An error means it has been reaped already: exited.
        let _ = tokio::task::spawn_blocking(move || os::wait_child_exited(entry.pid)).await;
    }

    /// Ends the child's whole group and reaps the child: asks it to end (on Unix,
    /// `SIGTERM`), then ends whatever still runs (on Unix, `SIGKILL`) once the group has
    /// emptied or `grace` has passed. No signal is sent once the child has been reaped.
    pub async fn end(&self, child: &mut tokio::process::Child, grace: Duration) {
        self.0.signal(GroupSignal::Terminate);
        let deadline = tokio::time::Instant::now() + grace;
        while self.0.has_live_member() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.0.signal(GroupSignal::Kill);
        let _ = self.wait(child).await;
    }

    /// Ends the child's group at once (on Unix, `SIGKILL`), unless it has been reaped; for
    /// a caller that cannot wait (a destructor). Whoever owns the child reaps it.
    pub fn kill(&self) {
        self.0.signal(GroupSignal::Kill);
    }
}

impl Drop for ChildGroup {
    fn drop(&mut self) {
        lock(&CHILD_GROUPS).retain(|e| !std::sync::Arc::ptr_eq(e, &self.0));
        // Whoever reaps the child now, nothing signals its id again: the exit hook may
        // have taken the list before the line above.
        *lock(&self.0.unreaped) = false;
    }
}

/// Clean-ups for the exit hook to run once the children's groups have ended ([`at_exit`]).
#[allow(clippy::type_complexity)]
static EXIT_TIDIES: std::sync::Mutex<Vec<(u64, Box<dyn FnOnce() + Send>)>> =
    std::sync::Mutex::new(Vec::new());

/// Registers `tidy` to run at the app's ordinary exit, after the exit hook has ended every
/// child's group (what a merge tool left beside a file, say); dropping the returned guard
/// takes it back unrun. `tidy` must not panic or wait on a lock the app may hold.
pub fn at_exit(tidy: impl FnOnce() + Send + 'static) -> ExitTidy {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ensure_exit_hook();
    lock(&EXIT_TIDIES).push((id, Box::new(tidy)));
    ExitTidy(id)
}

/// A clean-up registered with [`at_exit`]; taken back, unrun, when dropped.
pub struct ExitTidy(u64);

impl Drop for ExitTidy {
    fn drop(&mut self) {
        lock(&EXIT_TIDIES).retain(|(id, _)| *id != self.0);
    }
}

/// Runs and forgets every clean-up registered with [`at_exit`]. Public so a test can run
/// them without exiting; the app never calls it. Never panics.
#[doc(hidden)]
pub fn run_exit_tidies() {
    let tidies = std::mem::take(&mut *lock(&EXIT_TIDIES));
    for (_, tidy) in tidies {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(tidy));
    }
}

/// Registers [`end_children_at_exit`] with `atexit`, once.
fn ensure_exit_hook() {
    static AT_EXIT: std::sync::Once = std::sync::Once::new();
    AT_EXIT.call_once(|| os::at_exit(exit_hook));
}

/// The function `atexit` calls: `end_children_at_exit`.
extern "C" fn exit_hook() {
    end_children_at_exit();
}

/// What the exit hook does: ends every registered child's group and every shell not yet
/// reaped. The exit hook runs it on every system; on Windows the app also calls it at the
/// end of `RunEvent::Exit` (`src-tauri/src/lib.rs`), since the hook may not run there, and
/// a second run finds its lists empty. Public for that, and so a test can run it without
/// exiting.
///
/// Children's groups are asked to end first (on Unix, `SIGTERM`, so Git removes its lock
/// files), given at most [`CHILD_TERM_GRACE`] together, then killed; shells are ended as
/// [`end_shells_at_exit`] says. Never panics (it runs inside `exit`).
#[doc(hidden)]
pub fn end_children_at_exit() {
    let children = std::mem::take(&mut *lock(&CHILD_GROUPS));
    for child in &children {
        child.signal(GroupSignal::Terminate);
    }
    let deadline = std::time::Instant::now() + CHILD_TERM_GRACE;
    while children.iter().any(|c| c.has_live_member()) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    for child in &children {
        child.signal(GroupSignal::Kill);
    }
    run_exit_tidies();
    end_shells_at_exit();
}

/// A program that prints nothing and exits non-zero: the prompt helper used when
/// no prompt may be answered. Safety: with it, no prompt can be answered.
pub fn no_answer_program() -> PathBuf {
    os::no_answer_program()
}

/// Listens for credential prompts on a local socket at `path`. The folder holding it
/// is made owner-only (0700), anything already at `path` is removed (never reused),
/// and the socket is owner-only (0600).
///
/// `Io` when the path is too long for a socket, or the folder cannot be made private.
pub fn prompt_listen(path: &Path) -> Result<PromptListener> {
    let len = path.as_os_str().len();
    if len > os::MAX_SOCKET_PATH {
        return Err(CoreError {
            kind: ErrorKind::Io,
            message: format!(
                "The prompt socket path is too long ({len} bytes; at most {} fit).",
                os::MAX_SOCKET_PATH
            ),
            detail: Some(path.display().to_string()),
            log_entry: None,
            access: None,
        });
    }
    let io_error = |what: &str, e: std::io::Error| CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not {what} for credential prompts."),
        detail: Some(format!("{}: {e}", path.display())),
        log_entry: None,
        access: None,
    };
    // A socket lives in a folder of ours; a Windows pipe name (`\\.\pipe\…`) lives in no
    // folder, and the pipe's own DACL keeps others out.
    #[cfg(unix)]
    {
        let dir = path.parent().ok_or_else(|| {
            io_error("use the socket folder", std::io::ErrorKind::NotFound.into())
        })?;
        os::make_private_dir(dir).map_err(|e| io_error("make the socket folder private", e))?;
    }
    let listener = os::listen(path).map_err(|e| io_error("listen", e))?;
    Ok(PromptListener(listener))
}

/// Connects to the prompt socket at `path`.
pub fn prompt_connect(path: &Path) -> std::io::Result<PromptStream> {
    os::connect(path).map(PromptStream)
}

/// True when `error`, from [`PromptListener::accept`], means the listener can serve no one
/// again (Windows: no new pipe instance could be made). Never on Unix, where every accept error
/// is transient.
pub(crate) fn listener_gone(error: &std::io::Error) -> bool {
    os::listener_gone(error)
}

/// A socket accepting prompt connections.
pub struct PromptListener(os::Listener);

impl PromptListener {
    /// Waits for the next connection. `Ok(None)` when the process at the other end
    /// runs as another user: that connection is closed without a word.
    pub fn accept(&self) -> std::io::Result<Option<PromptStream>> {
        let (stream, _) = self.0.accept()?;
        Ok(os::peer_is_same_user(&stream).then_some(PromptStream(stream)))
    }
}

/// One prompt connection.
pub struct PromptStream(os::Stream);

impl PromptStream {
    /// Limits how long any one read or write may wait; `None` waits forever.
    pub fn set_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.0.set_read_timeout(timeout)?;
        self.0.set_write_timeout(timeout)
    }
}

impl std::io::Read for PromptStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl std::io::Write for PromptStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Fills `buf` from the operating system's secure random generator.
pub fn random_bytes(buf: &mut [u8]) -> Result<()> {
    os::random_bytes(buf).map_err(|e| CoreError {
        kind: ErrorKind::Internal,
        message: "The system random generator failed.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })
}

/// Creates a new, randomly named folder inside `parent` that only this user can
/// enter (mode 0700), and returns its path. Names are short, so a socket inside fits.
pub fn create_private_dir(parent: &Path, prefix: &str) -> Result<PathBuf> {
    let mut last = None;
    for _ in 0..8 {
        let mut bytes = [0u8; 6];
        random_bytes(&mut bytes)?;
        let name: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let path = parent.join(format!("{prefix}{name}"));
        match os::create_private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => {
                last = Some(e);
                break;
            }
        }
    }
    Err(CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not create a private folder in {}.", parent.display()),
        detail: last.map(|e| e.to_string()),
        log_entry: None,
        access: None,
    })
}

/// Creates the folder `path`, which only this user can enter (mode 0700). Fails when
/// anything is there already.
pub fn create_private_dir_at(path: &Path) -> std::io::Result<()> {
    os::create_private_dir(path)
}

/// Writes `bytes` to a new file at `path` that only this user can read or write (mode
/// 0600), removing what was there first (a link itself, never what it points at). Never
/// writes through a link: the file is created only if nothing is at `path`.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    os::write_private_file(path, bytes)
}

/// Programs a command Git runs through the shell may name, by their full paths as Git's
/// shell sees them: copying a file, printing one, and picking a line out of one.
pub const COPY_PROGRAM: &str = os::COPY_PROGRAM;
/// The program that prints a file, by its full path as Git's shell sees it.
pub const CAT_PROGRAM: &str = os::CAT_PROGRAM;
/// The program that picks a line out of a file, by its full path as Git's shell sees it.
pub const SED_PROGRAM: &str = os::SED_PROGRAM;

/// The system GitPerseus runs on: `"macos"`, `"linux"` or `"windows"`.
pub const OS_NAME: &str = os::OS_NAME;

/// The null device as a path Git accepts: `/dev/null` on Unix (`NUL` on Windows).
pub const NULL_DEVICE: &str = os::NULL_DEVICE;

/// A value for `core.hooksPath` under which no hook can be found or planted, for runs that
/// must start none (a fetch the sign-in answers). `/dev/null` on Unix, which is not a folder.
///
/// `Io` when the system's form cannot be made safe.
pub fn no_hooks_path() -> Result<PathBuf> {
    os::no_hooks_path().map_err(|e| match e.kind() {
        // The folder holds something: the sentence names it ([`hooks_folder_not_empty`]).
        std::io::ErrorKind::DirectoryNotEmpty => CoreError::new(ErrorKind::Io, e.to_string()),
        _ => CoreError {
            kind: ErrorKind::Io,
            message: "Could not prepare the empty hooks folder.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        },
    })
}

/// `path` with every link resolved, in the form the rest of the app compares and joins:
/// on Unix, `realpath` (Windows: never a `\\?\` path; an error when one would be needed).
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    os::canonical(path)
}

/// Whether `a` and `b` name the same path, component by component: `==` on Unix (case
/// counts); Windows ignores case. For comparing paths from different sources (Git, a
/// picker, the disk); a check that a rule wants byte for byte (R1, `linked_at`) does not
/// use it.
pub fn same_path(a: &Path, b: &Path) -> bool {
    os::same_path(a, b)
}

/// Whether `path` starts with the whole components of `prefix`: `Path::starts_with` on Unix;
/// Windows ignores case.
pub fn path_starts_with(path: &Path, prefix: &Path) -> bool {
    os::path_starts_with(path, prefix)
}

/// Whether `name` may be one component of a repository-relative path from the interface:
/// not empty, `.`, `..` or `.git` in any letter case, and allowed by the system's own rule
/// (none on Unix; Windows adds its reserved names and characters). Safety: a path inside the
/// repository is checked by its text before the disk is touched.
pub fn name_allowed(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.eq_ignore_ascii_case(".git")
        && os::extra_name_rule(name)
}

/// The fields of a file's status that Git's stat check compares, as this system records
/// them; `None` where it records none (Windows has no inode, owner or group there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatFields {
    /// The size in bytes.
    pub size: u64,
    /// Last modification: seconds and nanoseconds since the epoch.
    pub mtime: (i64, i64),
    /// Last status change (Windows: creation): seconds and nanoseconds since the epoch.
    pub ctime: (i64, i64),
    /// The inode number.
    pub ino: Option<u64>,
    /// The owner's user id.
    pub uid: Option<u32>,
    /// The owner's group id.
    pub gid: Option<u32>,
}

/// The [`StatFields`] of `meta` (read with `symlink_metadata`).
pub fn stat_fields(meta: &std::fs::Metadata) -> StatFields {
    os::stat_fields(meta)
}

/// The text of `path` as it may go into the one shell line GitPerseus writes (the SSH command's
/// key path); `None` when it cannot be written as text, and then no identity option is
/// given. The caller still refuses quotes and the characters ssh expands.
pub fn shell_word_path(path: &Path) -> Option<String> {
    os::shell_word_path(path)
}

/// Where the credential prompt's private folder is made: the per-user temporary folder on
/// macOS.
pub fn prompt_parent_dir() -> PathBuf {
    os::prompt_parent_dir()
}

/// The prompt endpoint named `name` for the private folder `dir`: the socket's path on Unix
/// (Windows: a pipe name with 128 random bits). It travels to the helper in
/// `PERSEUS_ASKPASS_SOCK`.
pub fn prompt_endpoint(dir: &Path, name: &str) -> PathBuf {
    os::prompt_endpoint(dir, name)
}

/// This process's environment, every variable whose name and value are text (Windows:
/// names upper-cased, so `Path` is `PATH`). The fallback when the login shell gives none.
pub fn process_env() -> HashMap<String, String> {
    os::process_env()
}

/// The program `name` in the folder `dir`, when one is there that this system would run
/// (Unix: an executable file of that name; Windows also tries `PATHEXT`). Only says whether
/// it exists: Git, not GitPerseus, runs it.
pub fn program_in(dir: &Path, name: &str) -> Option<PathBuf> {
    os::program_in(dir, name)
}

/// Replaces the existing file `target` by `temp` (beside it) at once. Unix: `rename`, which
/// keeps nothing of the target, so the caller copies the attributes onto `temp` first
/// ([`copy_attributes`]). Windows (stream S2): keeps the target's access control list and
/// streams, and retries a sharing error a few times.
pub fn replace_keeping_attributes(temp: &Path, target: &Path) -> std::io::Result<()> {
    os::replace_keeping_attributes(temp, target)
}

/// Moves `from` to the name `to`, replacing what is there: a link at `to` is replaced, never
/// followed.
pub fn rename_over(from: &Path, to: &Path) -> std::io::Result<()> {
    os::rename_over(from, to)
}

/// Starts the child without a console window (Windows' `CREATE_NO_WINDOW`); nothing on Unix.
pub fn no_console(cmd: &mut Command) {
    os::no_console(cmd);
}

/// [`no_console`] for a child of the async runtime.
pub fn no_console_tokio(cmd: &mut tokio::process::Command) {
    os::no_console_tokio(cmd);
}

/// The folder the app's SSH key folder goes in, from the app's settings folder `config` and
/// its local data folder `local_data`: one that does not roam between machines (macOS:
/// `config`).
pub fn key_parent(config: &Path, local_data: &Path) -> PathBuf {
    os::key_parent(config, local_data)
}

/// Whether a working file's executable bit is compared with the index, given
/// `core.fileMode` (`file_mode`, true when unset): always on Unix (as before the setting
/// was read; a repository there may set it false); on Windows only when it is true,
/// as Git for Windows compares it.
pub fn compares_executable_bit(file_mode: bool) -> bool {
    os::compares_executable_bit(file_mode)
}

/// Whether the working file at `path` counts as executable for Git's stat check and the
/// undo's records: its mode's executable bits on Unix; never on Windows, where a file has
/// no such bit and Git for Windows reports none (not [`is_executable`], which says whether
/// GitPerseus may run a program).
pub fn working_file_executable(path: &Path) -> bool {
    os::working_file_executable(path)
}

/// Whether Git may check a link entry out as a plain file holding the link's text: never
/// on Unix; on Windows when `core.symlinks` is not true (Git for Windows' default).
pub const LINKS_MAY_BE_FILES: bool = os::LINKS_MAY_BE_FILES;

/// Whether the system may refuse GitPerseus a link it makes: never on Unix; on Windows
/// without Developer Mode or elevation.
pub const MAKING_LINKS_MAY_BE_REFUSED: bool = os::MAKING_LINKS_MAY_BE_REFUSED;

/// Whether Git checks a link entry out as a link, given its own answer for `core.symlinks`
/// (`core_symlinks`: `None` when unset or unreadable): always on Unix, which never asks;
/// on Windows only when Git says true (unset counts as false, Git for Windows' default).
pub fn links_checked_out(core_symlinks: Option<bool>) -> bool {
    links_checked_out_for(LINKS_MAY_BE_FILES, core_symlinks)
}

/// [`links_checked_out`] for a system whose link entries may be files (`may_be_files`).
fn links_checked_out_for(may_be_files: bool, core_symlinks: Option<bool>) -> bool {
    !may_be_files || core_symlinks == Some(true)
}

/// Git's answer to `git config --type=bool --get <key>` as a probe returned it (exit code
/// and standard output): `Some` only for exit 0 with `true` or `false`; unset (exit 1), an
/// error or anything else is `None`.
pub(crate) fn config_bool(probe: Option<(i32, Vec<u8>)>) -> Option<bool> {
    match probe {
        Some((0, out)) => match out.trim_ascii() {
            b"true" => Some(true),
            b"false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the canonical path `path` lies inside the canonical path `prefix`, by whole
/// components: `Path::starts_with` on Unix; on Windows the drive or share compared without
/// ASCII case and every later component byte for byte
/// ([`windows_canonical_starts_with`]), because a canonical path already holds each name
/// in its real case and a case-sensitive folder may hold siblings that differ only in case.
/// For inside/outside decisions on canonical paths (rule R2).
pub fn canonical_starts_with(path: &Path, prefix: &Path) -> bool {
    os::canonical_starts_with(path, prefix)
}

/// Whether `a` and `b` are the same path with case counting past the drive or share:
/// `==` on Unix (as [`same_path`] there); on Windows [`canonical_starts_with`] both ways.
/// For a rule that accepts a path only when it is one GitPerseus was given (a picker's
/// folder): stricter than [`same_path`], which ignores case on Windows.
pub fn canonical_same(a: &Path, b: &Path) -> bool {
    os::canonical_same(a, b)
}

/// Whether `asked`, a path from the interface, is `listed`, a path the core has just
/// listed (rule R1): byte for byte on Unix; on Windows the two compare in one normal form
/// ([`windows_path_form`]: separators, the drive letter's case, no `\\?\`). Never a prefix
/// match, never through a link: text only.
pub fn listed_path_matches(listed: &str, asked: &str) -> bool {
    os::listed_path_matches(listed, asked)
}

/// Whether one component of a repository-relative path passes the system's own rule alone
/// (none on Unix; Windows refuses its reserved names and characters, `.git` with trailing
/// dots or spaces, and `git~1`), without [`name_allowed`]'s common rule. For a name that
/// becomes a path where the common rule has a meaning of its own (a clone's folder name).
pub fn system_name_allowed(name: &str) -> bool {
    os::extra_name_rule(name)
}

/// Whether every component of the repository-relative path `rel`, split at `/` (on
/// Windows also at `\`, which is a separator there), passes [`name_allowed`]. Safety: a
/// path inside the repository is checked by its text before the disk is touched (rule R2).
pub fn path_allowed(rel: &str) -> bool {
    components_allowed(rel, os::NAME_SEPARATORS)
}

/// [`path_allowed`] with the separators given.
fn components_allowed(rel: &str, separators: &[char]) -> bool {
    rel.split(separators).all(name_allowed)
}

/// The repository-relative path `rel` as Git is given it: its components joined with `/`.
/// On Windows `\` is a separator too, as [`path_allowed`] splits it, so `src\a` becomes
/// `src/a`; on Unix `\` is a character of a name and is kept. The one place a path from the
/// interface is put in Git's form.
pub fn git_path_form(rel: &str) -> String {
    joined_with_slashes(rel, os::NAME_SEPARATORS)
}

/// `rel` split at `separators` and joined with `/`.
fn joined_with_slashes(rel: &str, separators: &[char]) -> String {
    rel.split(separators).collect::<Vec<_>>().join("/")
}

/// Whether a repository-relative path Git listed (from the index, a tree, a record of one)
/// may be joined onto the working folder: always on Unix, where Git refuses `..`, `.git`
/// and empty components itself and nothing else is special; on Windows [`path_allowed`],
/// so a name committed elsewhere (`a\..\x`, `CON`, `a:b`) never reaches the disk as a path.
pub fn listed_path_allowed(rel: &str) -> bool {
    os::listed_path_allowed(rel)
}

/// The form of an environment variable's name that the filters compare: the name as it is
/// on Unix (case counts); upper-cased on Windows, where `Path` and `PATH`, `git_dir` and
/// `GIT_DIR` are one variable.
pub fn env_name_key(name: &str) -> std::borrow::Cow<'_, str> {
    os::env_name_key(name)
}

/// The system's own rule for the text of the app's key path in the one shell line, beyond
/// the caller's character check: none on Unix; on Windows a drive path with `/` separators
/// only ([`windows_identity_path_allowed`]).
pub fn identity_path_rule(text: &str) -> bool {
    os::identity_path_rule(text)
}

/// Whether a run the sign-in would answer is refused when no hooks path can be had
/// ([`no_hooks_path`] failed): never on Unix, where it cannot fail; on Windows, where it is
/// a folder that can hold something, the run is refused with the reason rather than started
/// plain without a word.
pub const REFUSES_WITHOUT_HOOKS_PATH: bool = os::REFUSES_WITHOUT_HOOKS_PATH;

/// The error the system's [`no_hooks_path`] gives when its empty hooks folder `folder`
/// holds something: kind `DirectoryNotEmpty`, its text the sentence the person sees
/// (`GitPerseus's empty hooks folder is not empty: <folder>`). For Windows' `no_hooks_path`
/// (stream W-A), which may build its own error instead, so it is allowed to go unused.
#[allow(dead_code)]
pub(crate) fn hooks_folder_not_empty(folder: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::DirectoryNotEmpty,
        format!(
            "GitPerseus's empty hooks folder is not empty: {}",
            folder.display()
        ),
    )
}

/// The keys that undo, as the core's sentences name them: `⌘Z` on macOS (Windows and
/// Linux: `Ctrl+Z`).
pub const UNDO_KEYS: &str = os::UNDO_KEYS;

/// `text`, a sentence the core writes with `⌘Z`, with this system's [`UNDO_KEYS`] in its
/// place: the very same text on macOS.
pub fn with_undo_keys(text: &str) -> std::borrow::Cow<'_, str> {
    keys_replaced(text, UNDO_KEYS)
}

/// `text` with every `⌘Z` replaced by `keys`; borrowed when nothing changes.
fn keys_replaced<'a>(text: &'a str, keys: &str) -> std::borrow::Cow<'a, str> {
    const WRITTEN: &str = "⌘Z";
    if keys == WRITTEN || !text.contains(WRITTEN) {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(text.replace(WRITTEN, keys))
    }
}

/// The one form two Windows paths compare in ([`listed_path_matches`]): a `\\?\` prefix
/// taken away (`\\?\UNC\srv\share` becomes `\\srv\share`), every `/` turned into `\`, and a
/// leading drive letter upper-cased. Nothing else changes: no `.` or `..` is resolved, no
/// other letter's case, no trailing separator, and nothing on the disk is read. Text work
/// only, so it is compiled and tested on every system.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_path_form(path: &str) -> String {
    let path = if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    };
    let mut out = path.replace('/', "\\");
    let bytes = out.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        out[..1].make_ascii_uppercase();
    }
    out
}

/// Whether `text`, the app's key path as [`shell_word_path`] wrote it on Windows, may go in
/// the one shell line (beyond the caller's check of quotes, `\`, `%`, `$` and control
/// characters): a drive letter, `:` and `/`, then more, with no backtick, no `\`, no
/// other `:` (an alternate stream) and no `//` (so never a UNC, device or `\\?\` path, nor
/// a drive-relative `C:x`), and no component that is empty, `.` or `..`. It starts with a
/// letter, so never with `-`. No component ends in a dot or a space (Windows drops them, so
/// the text would name another file) or is a reserved device name, with or without an
/// extension ([`windows_reserved_name`]). Text only, compiled and tested on every system.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_identity_path_allowed(text: &str) -> bool {
    let bytes = text.as_bytes();
    let drive =
        bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/';
    drive
        && !text.contains(['`', '\\'])
        && !text[2..].contains(':')
        && text[3..].split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.ends_with(['.', ' '])
                && !windows_reserved_name(part)
        })
}

/// Whether `name` is a Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0`-`COM9`,
/// `LPT0`-`LPT9`, `COM¹`-`COM³` and `LPT¹`-`LPT³` with superscript digits, `CONIN$`,
/// `CONOUT$`), in any case, alone or before a `.` or `:` (an
/// extension or a stream) or trailing spaces.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_reserved_name(name: &str) -> bool {
    let stem = name
        .split(['.', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        _ => {
            let digit = upper
                .strip_prefix("COM")
                .or_else(|| upper.strip_prefix("LPT"));
            let mut digit = digit.unwrap_or("").chars();
            matches!(
                (digit.next(), digit.next()),
                (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
            )
        }
    }
}

/// [`canonical_starts_with`] on Windows, on the text of two canonical paths: the leading
/// drive (`C:`) or share (`\\srv\share`) compared without ASCII case, then each component
/// of `prefix` equal, byte for byte, to the component of `path` at its place (`\` or `/`
/// separate; empty components are skipped). Never a match on a shared beginning of one
/// name (`C:\code\repo2` is not inside `C:\code\repo`). Text only, compiled and tested on
/// every system.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_canonical_starts_with(path: &str, prefix: &str) -> bool {
    let (path_root, path_rest) = windows_split_root(path);
    let (prefix_root, prefix_rest) = windows_split_root(prefix);
    if !path_root.eq_ignore_ascii_case(&prefix_root) {
        return false;
    }
    let path_parts: Vec<&str> = path_rest
        .split(['\\', '/'])
        .filter(|p| !p.is_empty())
        .collect();
    let prefix_parts: Vec<&str> = prefix_rest
        .split(['\\', '/'])
        .filter(|p| !p.is_empty())
        .collect();
    prefix_parts.len() <= path_parts.len()
        && prefix_parts.iter().zip(&path_parts).all(|(a, b)| a == b)
}

/// The root of a Windows path's text and the rest: `C:` for a drive path, `\\srv\share`
/// for a share (separators turned into `\`), empty when there is neither.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_split_root(path: &str) -> (String, &str) {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return (path[..2].to_string(), &path[2..]);
    }
    let unc = path
        .strip_prefix("\\\\")
        .or_else(|| path.strip_prefix("//"));
    if let Some(rest) = unc {
        let mut parts = rest.splitn(3, ['\\', '/']);
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        let tail = parts.next().unwrap_or("");
        return (format!("\\\\{server}\\{share}"), tail);
    }
    (String::new(), path)
}

/// The form of an environment variable's name the filters compare on Windows: upper-cased
/// in full Unicode, so a name the system takes for one of the filters' (`git_dir`, and any
/// spelling whose letters upper-case to it) is caught; it may catch more, which only drops
/// more. Compiled and tested on every system.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_env_name_key(name: &str) -> String {
    name.to_uppercase()
}

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    /// The program to start.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<std::ffi::OsString>,
}

/// The shell a terminal runs, with its arguments: on macOS `$SHELL`, else `/bin/zsh`, with
/// `-l` (a login shell).
pub fn terminal_shell() -> ShellCommand {
    os::terminal_shell()
}

/// Reads `major.minor.patch` from `git --version` output; extra parts are ignored
/// (`2.35.1.windows.2`) and a missing patch counts as 0.
pub fn parse_git_version(s: &str) -> Option<(u32, u32, u32)> {
    let version = s
        .trim()
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    let mut parts = version.split('.').map(|p| p.parse::<u32>().ok());
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

/// Runs `<path> --version`; `None` if it does not run or prints no version.
fn git_version(path: &std::path::Path) -> Option<(u32, u32, u32)> {
    let mut cmd = Command::new(path);
    no_console(&mut cmd);
    let out = cmd.arg("--version").env("LC_MESSAGES", "C").output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_git_version(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    /// Both systems' rules, tested on either: Windows turns `\` into `/`, Unix keeps it.
    #[test]
    fn a_path_reaches_git_with_slashes_between_its_parts() {
        let windows: &[char] = &['/', '\\'];
        let unix: &[char] = &['/'];
        assert_eq!(
            super::joined_with_slashes("src\\a b\\c.txt", windows),
            "src/a b/c.txt"
        );
        assert_eq!(super::joined_with_slashes("src/a\\b", windows), "src/a/b");
        assert_eq!(super::joined_with_slashes("src\\a", unix), "src\\a");
        assert_eq!(super::joined_with_slashes("src/a", unix), "src/a");
        assert_eq!(super::git_path_form("dir/naïve.txt"), "dir/naïve.txt");
    }

    /// A group dropped before its child was reaped is never signalled again: the
    /// exit hook may hold its entry, and the child's id may be reused once the runtime
    /// reaps it.
    #[tokio::test]
    #[cfg(unix)]
    async fn a_dropped_child_group_is_never_signalled_again() {
        let mut cmd = tokio::process::Command::new("sleep");
        cmd.arg("30");
        super::lead_own_group(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let group = super::ChildGroup::adopt(&child).unwrap();
        // As the exit hook holds it after taking the list.
        let entry = group.0.clone();
        drop(group);
        assert!(!*super::lock(&entry.unreaped));
        child.kill().await.unwrap();
    }

    /// `exited` returns once the child has exited, and leaves it unreaped: its group
    /// can still be signalled until `wait` reaps it.
    #[tokio::test]
    #[cfg(unix)]
    async fn exited_leaves_the_child_unreaped_until_wait() {
        let mut cmd = tokio::process::Command::new("true");
        super::lead_own_group(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let group = super::ChildGroup::adopt(&child).unwrap();
        group.exited().await;
        assert!(*super::lock(&group.0.unreaped));
        assert!(super::os::child_exited(group.0.pid).unwrap());
        assert!(group.wait(&mut child).await.unwrap().success());
        assert!(!*super::lock(&group.0.unreaped));
    }

    /// [`a_dropped_child_group_is_never_signalled_again`] on Windows: `cmd.exe` running
    /// `ping` on the loopback address stands in for `sleep`.
    #[tokio::test]
    #[cfg(windows)]
    async fn a_dropped_child_group_is_never_signalled_again_on_windows() {
        let mut cmd = tokio::process::Command::new("cmd.exe");
        cmd.args(["/d", "/c", "ping -n 30 127.0.0.1 >NUL"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        super::lead_own_group(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let group = super::ChildGroup::adopt(&child).unwrap();
        let entry = group.0.clone();
        drop(group);
        assert!(!*super::lock(&entry.unreaped));
        // The entry still holds the tree: end `ping` too, not only `cmd.exe`.
        entry.tree.end();
        // Bounded: a test never waits without a limit.
        let killed = tokio::time::timeout(super::Duration::from_secs(10), child.kill()).await;
        assert!(killed.is_ok(), "cmd.exe was not reaped within 10 s");
    }

    /// [`exited_leaves_the_child_unreaped_until_wait`] on Windows, with `cmd.exe /c exit 0`
    /// for `true`.
    #[tokio::test]
    #[cfg(windows)]
    async fn exited_leaves_the_child_unreaped_until_wait_on_windows() {
        let mut cmd = tokio::process::Command::new("cmd.exe");
        cmd.args(["/d", "/c", "exit 0"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        super::lead_own_group(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let group = super::ChildGroup::adopt(&child).unwrap();
        // Each wait bounded: a test never waits without a limit.
        let limit = super::Duration::from_secs(10);
        tokio::time::timeout(limit, group.exited())
            .await
            .expect("cmd.exe was not seen to exit within 10 s");
        assert!(*super::lock(&group.0.unreaped));
        assert!(super::os::child_exited(group.0.pid).unwrap());
        let status = tokio::time::timeout(limit, group.wait(&mut child))
            .await
            .expect("cmd.exe was not reaped within 10 s");
        assert!(status.unwrap().success());
        assert!(!*super::lock(&group.0.unreaped));
    }

    #[test]
    #[cfg(unix)]
    fn marked_env_skips_banners_and_keeps_newlines() {
        let out = b"Welcome!\nlast login\nMARKA=1\0B=two\nlines\0C=x=y\0MARK trailing prompt$ ";
        let env = super::parse_marked_env(out, "MARK").unwrap();
        assert_eq!(env.len(), 3);
        assert_eq!(env["A"], "1");
        assert_eq!(env["B"], "two\nlines");
        assert_eq!(env["C"], "x=y");
    }

    #[test]
    #[cfg(unix)]
    fn marked_env_needs_both_markers() {
        assert!(super::parse_marked_env(b"banner MARKA=1\0", "MARK").is_none());
        assert!(super::parse_marked_env(b"no markers", "MARK").is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn default_shell_is_dollar_shell_else_zsh() {
        use std::ffi::OsString;
        use std::path::PathBuf;
        let rule = super::os::shell_or_default;
        assert_eq!(
            rule(Some(OsString::from("/usr/local/bin/fish"))),
            PathBuf::from("/usr/local/bin/fish")
        );
        assert_eq!(rule(Some(OsString::new())), PathBuf::from("/bin/zsh"));
        assert_eq!(rule(None), PathBuf::from("/bin/zsh"));
        // Nothing is launched: the rule applied to this process's own `$SHELL`.
        assert_eq!(
            super::terminal_shell().program,
            rule(std::env::var_os("SHELL"))
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn process_start_time_is_before_now_and_within_a_minute() {
        use std::time::{Duration, SystemTime};
        let started = super::process_start_time();
        let age = SystemTime::now()
            .duration_since(started)
            .expect("the process started before now");
        assert!(age < Duration::from_secs(60), "started {age:?} ago");
    }
}

/// The login-shell probe leaves no process behind. Every test runs a stand-in shell
/// script (never the user's own shell); each records its process ids in files, and a
/// [`StandIn`] guard ends whatever is still running when the test ends, even on failure.
#[cfg(all(test, unix))]
mod shell_probe_tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// Grace period plus escalation, with room for a busy machine.
    const ENDED_WITHIN: Duration = Duration::from_secs(5);

    /// A stand-in shell in a folder of its own. It writes its process id to
    /// `shell.pid`, and the id of the background child it starts, if any, to
    /// `child.pid`. Every file path in its script is absolute, written in when the script
    /// is made: no command substitution, so no fork, while a signal is being handled.
    struct StandIn {
        dir: tempfile::TempDir,
    }

    impl StandIn {
        /// `body` runs after the pid file is written; `$2` holds the probe's script, and
        /// `{DIR}` in it stands for the folder (single-quoted where it is used).
        fn new(body: &str) -> StandIn {
            let dir = tempfile::tempdir().unwrap();
            let body = body.replace("{DIR}", &dir.path().display().to_string());
            let script = format!(
                "#!/bin/sh\necho $$ > '{}'\n{body}",
                dir.path().join("shell.pid").display()
            );
            let path = dir.path().join("shell");
            std::fs::write(&path, script).unwrap();
            let ok = Command::new("chmod").arg("+x").arg(&path).status().unwrap();
            assert!(ok.success());
            StandIn { dir }
        }

        /// Starts a child that sleeps for ever, and then answers the probe.
        fn with_child(trap: &str, after: &str) -> StandIn {
            StandIn::new(&format!(
                "{trap}\n( while :; do sleep 1; done ) &\necho $! > '{{DIR}}/child.pid'\n{after}"
            ))
        }

        fn shell(&self) -> PathBuf {
            self.dir.path().join("shell")
        }

        /// The process id written to `name`, waiting up to two seconds for it.
        fn pid(&self, name: &str) -> libc::pid_t {
            let file = self.dir.path().join(name);
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(pid) = read_pid(&file) {
                    return pid;
                }
                assert!(Instant::now() < deadline, "{name} was never written");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// Waits until the stand-in has written the file `name`.
        fn written_within(&self, name: &str, limit: Duration) {
            let deadline = Instant::now() + limit;
            while !self.dir.path().join(name).exists() {
                assert!(Instant::now() < deadline, "{name} was never written");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn pids(&self) -> Vec<libc::pid_t> {
            ["shell.pid", "child.pid"]
                .iter()
                .filter_map(|name| read_pid(&self.dir.path().join(name)))
                .collect()
        }

        /// True while `pid` is one of this stand-in's processes: alive, and running
        /// the script in this folder (so a reused process id is never mistaken for it).
        fn runs(&self, pid: libc::pid_t) -> bool {
            // SAFETY: signal 0 only checks that the process exists.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return false;
            }
            let out = Command::new("ps")
                .args(["-o", "stat=,command=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let line = String::from_utf8_lossy(&out.stdout);
            !line.trim_start().starts_with('Z')
                && line.contains(&*self.dir.path().to_string_lossy())
        }

        /// Waits until none of the stand-in's processes is running; false if one
        /// still is after `limit`.
        fn all_gone_within(&self, limit: Duration) -> bool {
            let deadline = Instant::now() + limit;
            loop {
                if !self.pids().into_iter().any(|pid| self.runs(pid)) {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            for pid in self.pids() {
                if self.runs(pid) {
                    // SAFETY: a process this test started, checked just above.
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                }
            }
        }
    }

    /// Polls until `thread` has finished; false if it still runs after `limit`.
    fn finished_within<T>(thread: &std::thread::JoinHandle<T>, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    fn read_pid(file: &Path) -> Option<libc::pid_t> {
        std::fs::read_to_string(file).ok()?.trim().parse().ok()
    }

    /// Prints the markers and the environment, then never exits: a startup file left
    /// a worker running and the shell waits for it.
    const ANSWER_THEN_WAIT: &str = "/bin/sh -c \"$2\"\nwait\n";

    #[test]
    fn a_shell_that_never_exits_is_ended_after_the_grace_period() {
        let stand_in = StandIn::with_child("", ANSWER_THEN_WAIT);
        let started = Instant::now();
        let env = super::login_shell_env_from(&stand_in.shell(), Duration::from_secs(5)).unwrap();
        let returned = Instant::now();
        // Keys only: a failure must not print the environment it read.
        assert!(env.contains_key("PATH"), "{:?}", env.keys());
        assert!(
            returned - started < Duration::from_secs(2),
            "the caller waited {:?}",
            returned - started
        );
        let shell = stand_in.pid("shell.pid");
        let child = stand_in.pid("child.pid");
        let running = stand_in.runs(shell);
        // Only meaningful if checked within the grace period, measured from the return.
        if returned.elapsed() < super::SHELL_GRACE {
            assert!(running, "the shell got no grace period");
        }
        assert!(
            stand_in.all_gone_within(ENDED_WITHIN),
            "still running: shell {} child {}",
            stand_in.runs(shell),
            stand_in.runs(child)
        );
    }

    #[test]
    fn a_shell_that_survives_terminate_is_killed_after_the_escalation() {
        // Both the shell and its child note `SIGTERM` in a file and carry on.
        let note = |file: &str| format!("trap \"echo >> '{{DIR}}/{file}'\" TERM");
        let stand_in = StandIn::new(&format!(
            "{}\n( {}; while :; do sleep 1; done ) &\necho $! > '{{DIR}}/child.pid'\n\
             /bin/sh -c \"$2\"\nwhile :; do sleep 1; done\n",
            note("shell.term"),
            note("child.term"),
        ));
        let probe = super::probe_shell(&stand_in.shell(), Duration::from_secs(5));
        probe.env.unwrap();
        stand_in.pid("child.pid");
        // Terminate was sent and survived; only the kill can end them.
        stand_in.written_within("shell.term", ENDED_WITHIN);
        stand_in.written_within("child.term", ENDED_WITHIN);
        assert_eq!(
            probe.ending.unwrap().join().unwrap(),
            super::ShellEnd::Ended
        );
        assert!(stand_in.all_gone_within(ENDED_WITHIN), "still running");
    }

    #[test]
    fn a_shell_that_exits_by_itself_leaves_nothing() {
        let stand_in = StandIn::new("exec /bin/sh -c \"$2\"\n");
        let probe = super::probe_shell(&stand_in.shell(), Duration::from_secs(5));
        assert!(probe.env.unwrap().contains_key("PATH"));
        // Its exit was seen without reaping it; the group was ended, then the shell
        // reaped, so no signal followed the reap.
        assert_eq!(
            probe.ending.unwrap().join().unwrap(),
            super::ShellEnd::ByItself
        );
        stand_in.pid("shell.pid");
        assert!(stand_in.all_gone_within(ENDED_WITHIN), "still running");
    }

    #[test]
    fn a_shell_that_never_answers_times_out_and_its_group_is_ended() {
        let stand_in = StandIn::with_child("", "wait\n");
        let probe = super::probe_shell(&stand_in.shell(), Duration::from_secs(2));
        let reader = probe.reader.unwrap();
        let err = probe.env.unwrap_err();
        assert_eq!(err.kind, crate::ErrorKind::Io);
        assert!(
            err.message.contains("did not answer within 2000 ms"),
            "{}",
            err.message
        );
        stand_in.pid("child.pid");
        assert!(stand_in.all_gone_within(ENDED_WITHIN), "still running");
        assert!(
            finished_within(&reader, ENDED_WITHIN),
            "the reader thread was left"
        );
    }

    #[test]
    fn a_shell_that_exits_by_itself_leaving_a_child_has_its_group_ended() {
        let stand_in = StandIn::with_child("", "/bin/sh -c \"$2\"\nexit 0\n");
        let probe = super::probe_shell(&stand_in.shell(), Duration::from_secs(5));
        assert!(probe.env.unwrap().contains_key("PATH"));
        stand_in.pid("child.pid");
        assert_eq!(
            probe.ending.unwrap().join().unwrap(),
            super::ShellEnd::ByItself
        );
        assert!(stand_in.all_gone_within(ENDED_WITHIN), "the child was left");
    }

    #[test]
    fn a_shell_that_exits_without_answering_while_its_child_holds_the_pipe_is_ended() {
        let stand_in = StandIn::with_child("", "exit 0\n");
        let probe = super::probe_shell(&stand_in.shell(), Duration::from_secs(2));
        let err = probe.env.unwrap_err();
        assert!(
            err.message.contains("did not answer within 2000 ms"),
            "{}",
            err.message
        );
        stand_in.pid("child.pid");
        assert!(stand_in.all_gone_within(ENDED_WITHIN), "the child was left");
        assert!(
            finished_within(&probe.reader.unwrap(), ENDED_WITHIN),
            "the reader thread still waits on the pipe"
        );
    }

    /// Set to a stand-in's folder when this test binary is run again as
    /// [`exit_helper`], with `MODE` saying when it exits.
    const HELPER_DIR: &str = "PERSEUS_TEST_SHELL_EXIT_DIR";
    const HELPER_MODE: &str = "PERSEUS_TEST_SHELL_EXIT_MODE";

    /// Not a test: run by [`exits_while`] in a process of its own, which exits while
    /// a probe is pending (`pending`) or in its grace period (`grace`).
    #[test]
    #[ignore = "run only by exits_while, in a process of its own"]
    fn exit_helper() {
        let (Some(dir), Some(mode)) = (
            std::env::var_os(HELPER_DIR),
            std::env::var(HELPER_MODE).ok(),
        ) else {
            return;
        };
        let dir = PathBuf::from(dir);
        let shell = dir.join("shell");
        if mode == "grace" {
            super::login_shell_env_from(&shell, Duration::from_secs(5)).unwrap();
        } else {
            std::thread::spawn(move || {
                super::login_shell_env_from(&shell, Duration::from_secs(60))
            });
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while read_pid(&dir.join("child.pid")).is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::process::exit(0);
    }

    /// Runs [`exit_helper`] in a new process with a stand-in shell; once that process
    /// has exited, nothing the probe started may still run.
    fn exits_while(mode: &str, stand_in: &StandIn) {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "platform::shell_probe_tests::exit_helper",
                "--exact",
                "--ignored",
            ])
            .env(HELPER_DIR, stand_in.dir.path())
            .env(HELPER_MODE, mode)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        stand_in.pid("child.pid");
        assert!(
            stand_in.all_gone_within(Duration::from_secs(3)),
            "the probe outlived the app"
        );
    }

    #[test]
    fn an_app_exiting_while_the_probe_is_pending_ends_the_shell() {
        exits_while("pending", &StandIn::with_child("", "wait\n"));
    }

    #[test]
    fn an_app_exiting_during_the_grace_period_ends_the_shell() {
        exits_while("grace", &StandIn::with_child("", ANSWER_THEN_WAIT));
    }
}

/// The seam's portable helpers: on this system each gives what its call sites computed
/// before the seam existed (port-spec 3.6, item 2).
#[cfg(test)]
mod seam_tests {
    #[cfg(unix)]
    use std::path::{Path, PathBuf};

    #[test]
    #[cfg(target_os = "macos")]
    fn os_name_says_macos() {
        assert_eq!(super::OS_NAME, "macos");
    }

    #[test]
    #[cfg(unix)]
    fn the_null_device_and_the_hooks_path_are_dev_null() {
        assert_eq!(super::NULL_DEVICE, "/dev/null");
        assert_eq!(super::no_hooks_path().unwrap(), PathBuf::from("/dev/null"));
    }

    #[test]
    #[cfg(unix)]
    fn canonical_is_canonicalize() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        for path in [dir.path().to_path_buf(), real.clone(), link.join(".")] {
            assert_eq!(
                super::canonical(&path).unwrap(),
                path.canonicalize().unwrap()
            );
        }
        let missing = dir.path().join("missing");
        assert_eq!(
            super::canonical(&missing).unwrap_err().kind(),
            missing.canonicalize().unwrap_err().kind()
        );
    }

    #[test]
    #[cfg(unix)]
    fn same_path_and_path_starts_with_are_eq_and_starts_with() {
        let paths = ["/a/b", "/a/b/", "/a/./b", "/A/b", "/a", "/a/bc", "a/b", "/"];
        for a in paths {
            for b in paths {
                let (a, b) = (Path::new(a), Path::new(b));
                assert_eq!(super::same_path(a, b), a == b, "{a:?} {b:?}");
                assert_eq!(
                    super::path_starts_with(a, b),
                    a.starts_with(b),
                    "{a:?} {b:?}"
                );
            }
        }
    }

    /// The component rule `Repo::check_relative` and `Repo::resolve_inside` applied before
    /// the seam: no empty, `.`, `..` or `.git` in any letter case.
    #[cfg(unix)]
    fn old_rule(name: &str) -> bool {
        !matches!(name, "" | "." | "..") && !name.eq_ignore_ascii_case(".git")
    }

    #[test]
    fn name_allowed_keeps_todays_rule() {
        for name in ["", ".", "..", ".git", ".GIT", ".Git"] {
            assert!(!super::name_allowed(name), "{name:?}");
        }
        for name in ["a", "a b", ".gitignore", "git", "..a", ".github", "ä"] {
            assert!(super::name_allowed(name), "{name:?}");
        }
        // Allowed on Unix; Windows drops a final dot, so Git for Windows refuses it there.
        #[cfg(unix)]
        assert!(super::name_allowed("..."));
        #[cfg(windows)]
        assert!(!super::name_allowed("..."));
        #[cfg(unix)]
        for name in [
            "", ".", "..", ".git", ".GIT", "a", ".git.", ".git ", "GIT~1", "a:b", "a\\b", "CON",
            "nul.txt", "a?", "x.",
        ] {
            assert_eq!(super::name_allowed(name), old_rule(name), "{name:?}");
        }
    }

    #[test]
    #[cfg(unix)]
    fn stat_fields_are_the_metadata_fields() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, b"twelve bytes").unwrap();
        let meta = std::fs::symlink_metadata(&file).unwrap();
        let fields = super::stat_fields(&meta);
        assert_eq!(
            fields,
            super::StatFields {
                size: meta.len(),
                mtime: (meta.mtime(), meta.mtime_nsec()),
                ctime: (meta.ctime(), meta.ctime_nsec()),
                ino: Some(meta.ino()),
                uid: Some(meta.uid()),
                gid: Some(meta.gid()),
            }
        );
        assert_eq!(fields.size, 12);
    }

    #[test]
    #[cfg(unix)]
    fn shell_word_path_is_the_path_text() {
        use std::os::unix::ffi::OsStrExt;
        for text in ["/a b/c", "/k'ey", "relative", "/x\\y"] {
            assert_eq!(
                super::shell_word_path(Path::new(text)),
                Path::new(text).to_str().map(str::to_string)
            );
        }
        let not_utf8 = Path::new(std::ffi::OsStr::from_bytes(b"/a\xff"));
        assert_eq!(super::shell_word_path(not_utf8), None);
    }

    #[test]
    #[cfg(unix)]
    fn the_prompt_endpoint_is_the_socket_in_the_folder() {
        let dir = Path::new("/private/tmp/perseus-abc");
        assert_eq!(
            super::prompt_endpoint(dir, "askpass.sock"),
            dir.join("askpass.sock")
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_prompt_folder_goes_in_the_temporary_folder_on_macos() {
        assert_eq!(super::prompt_parent_dir(), std::env::temp_dir());
    }

    #[test]
    #[cfg(unix)]
    fn no_accept_error_means_the_listener_is_gone_on_unix() {
        for kind in [
            std::io::ErrorKind::BrokenPipe,
            std::io::ErrorKind::Other,
            std::io::ErrorKind::Interrupted,
        ] {
            assert!(!super::listener_gone(&std::io::Error::from(kind)));
        }
    }

    #[test]
    #[cfg(unix)]
    fn prompt_listen_makes_the_socket_folder_private_and_says_when_it_cannot() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        // A missing folder is made, mode 0700, and the socket listens in it.
        let dir = tmp.path().join("p");
        drop(super::prompt_listen(&dir.join("s")).unwrap());
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        // A file where the folder should be: the folder step's own sentence and detail.
        let file = tmp.path().join("f");
        std::fs::write(&file, b"").unwrap();
        let socket = file.join("s");
        let err = super::prompt_listen(&socket).err().unwrap();
        assert_eq!(err.kind, crate::ErrorKind::Io);
        assert_eq!(
            err.message,
            "Could not make the socket folder private for credential prompts."
        );
        assert_eq!(
            err.detail,
            Some(format!("{}: it is not a folder", socket.display()))
        );
        // No folder at all.
        let err = super::prompt_listen(Path::new("/")).err().unwrap();
        assert_eq!(
            err.message,
            "Could not use the socket folder for credential prompts."
        );
        assert_eq!(err.detail, Some("/: entity not found".to_string()));
    }

    #[test]
    #[cfg(unix)]
    fn process_env_is_the_utf8_environment() {
        let old: std::collections::HashMap<String, String> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        assert_eq!(super::process_env(), old);
    }

    #[test]
    #[cfg(unix)]
    fn program_in_is_an_executable_file_in_the_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("tool");
        std::fs::write(&tool, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.path().join("plain"), b"").unwrap();
        assert_eq!(super::program_in(dir.path(), "tool"), Some(tool));
        assert_eq!(super::program_in(dir.path(), "plain"), None);
        assert_eq!(super::program_in(dir.path(), "missing"), None);
    }

    #[test]
    #[cfg(unix)]
    fn replacing_and_renaming_take_the_name_and_never_follow_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let (temp, target) = (dir.path().join("t"), dir.path().join("target"));
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(&temp, b"new").unwrap();
        super::replace_keeping_attributes(&temp, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(!temp.exists());

        let (victim, link) = (dir.path().join("victim"), dir.path().join("link"));
        std::fs::write(&victim, b"kept").unwrap();
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        std::fs::write(&temp, b"settings").unwrap();
        super::rename_over(&temp, &link).unwrap();
        assert!(!link.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&link).unwrap(), b"settings");
        assert_eq!(std::fs::read(&victim).unwrap(), b"kept");
    }

    #[test]
    #[cfg(unix)]
    fn no_console_leaves_a_command_as_it_was() {
        let mut cmd = std::process::Command::new("/usr/bin/true");
        cmd.arg("x").env("A", "1");
        let before = format!("{cmd:?}");
        super::no_console(&mut cmd);
        assert_eq!(format!("{cmd:?}"), before);
        let mut cmd = tokio::process::Command::new("/usr/bin/true");
        cmd.arg("x");
        let before = format!("{cmd:?}");
        super::no_console_tokio(&mut cmd);
        assert_eq!(format!("{cmd:?}"), before);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_key_folder_goes_beside_the_settings() {
        let (config, local) = (Path::new("/c/config"), Path::new("/c/local"));
        assert_eq!(super::key_parent(config, local), config);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_terminal_shell_is_the_login_shell_with_dash_l() {
        let shell = super::terminal_shell();
        assert_eq!(
            shell.program,
            super::os::shell_or_default(std::env::var_os("SHELL"))
        );
        assert_eq!(shell.args, vec![std::ffi::OsString::from("-l")]);
    }
}

/// The repository rules of stream W-E: the text rules Windows uses, run on every system
/// (table-driven, with the hostile names), and the forms macOS keeps.
#[cfg(test)]
mod repository_rule_tests {
    use std::path::Path;

    #[test]
    fn windows_path_form_changes_only_separators_drive_case_and_the_long_prefix() {
        let cases = [
            ("C:/Users/a/wt", r"C:\Users\a\wt"),
            (r"c:\Users\a\wt", r"C:\Users\a\wt"),
            (r"\\?\C:\Users\a\wt", r"C:\Users\a\wt"),
            (r"\\?\UNC\srv\share\wt", r"\\srv\share\wt"),
            ("//srv/share/wt", r"\\srv\share\wt"),
            (r"C:\Users\A\wt", r"C:\Users\A\wt"),
            (r"C:\a\..\b", r"C:\a\..\b"),
            (r"C:\a\", r"C:\a\"),
            (r"\\.\C:\a", r"\\.\C:\a"),
            ("relative/x", r"relative\x"),
        ];
        for (given, form) in cases {
            assert_eq!(super::windows_path_form(given), form, "{given}");
        }
    }

    #[test]
    fn listed_paths_match_byte_for_byte_on_unix() {
        #[cfg(unix)]
        {
            assert!(super::listed_path_matches("/a/wt", "/a/wt"));
            for asked in ["/a/wt/", "/A/wt", "/a/wt/x", "/a", "/a/./wt", "/a//wt"] {
                assert!(!super::listed_path_matches("/a/wt", asked), "{asked}");
            }
        }
    }

    #[test]
    fn the_windows_key_path_rule() {
        for good in [
            "C:/Users/a/AppData/Local/com.gitperseus.app/ssh/perseus_ed25519",
            "d:/a b/k",
        ] {
            assert!(super::windows_identity_path_allowed(good), "{good}");
        }
        for bad in [
            r"C:\Users\a\k",
            "C:Users/a/k",
            "C:/",
            "//srv/share/k",
            "/a/k",
            "-C:/a/k",
            "C:/a/../k",
            "C:/a/./k",
            "C:/a//k",
            "C:/a/k/",
            "C:/a`b/k",
            "C:/a/k:stream",
            "C:/a./k",
            "C:/a /k",
            "C:/NUL/k",
            "C:/a/con.txt",
            "C:/a/Com1/k",
            "C:/a/lpt9.x/k",
            "C:/a/CONOUT$/k",
            "C:/a/COM\u{b9}/k",
            "C:/a/lpt\u{b3}.log",
            "\\\\?\\C:/a/k",
            "rel/k",
            "",
        ] {
            assert!(!super::windows_identity_path_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn windows_reserved_names_are_known_in_any_case_and_with_an_extension() {
        for name in [
            "CON",
            "nul",
            "Aux.txt",
            "com0",
            "LPT9",
            "conin$",
            "NUL.tar.gz",
            "con ",
            "COM\u{b9}",
            "com\u{b2}.txt",
            "LPT\u{b3}",
            "lpt\u{b9}",
        ] {
            assert!(super::windows_reserved_name(name), "{name}");
        }
        for name in [
            "CONS",
            "com10",
            "lpt",
            "nul_",
            "a",
            "COMx",
            "xcon",
            "COM\u{2074}",
            "LPT\u{b9}\u{b2}",
        ] {
            assert!(!super::windows_reserved_name(name), "{name}");
        }
    }

    /// Two canonical Windows paths: only the drive or share ignores case; the rest is byte
    /// for byte, by whole components.
    #[test]
    fn windows_canonical_paths_are_inside_only_by_exact_components() {
        let inside = [
            (r"C:\code\r\x", r"C:\code\r"),
            (r"c:\code\r\x", r"C:\code\r"),
            (r"C:\code\r", r"C:\code\r"),
            (r"C:\code\r\", r"c:\code\r"),
            (r"\\srv\share\r\x", r"\\SRV\Share\r"),
            ("C:/code/r/x", r"C:\code\r"),
        ];
        for (path, prefix) in inside {
            assert!(
                super::windows_canonical_starts_with(path, prefix),
                "{path} in {prefix}"
            );
        }
        let outside = [
            (r"C:\code\R\secret", r"C:\code\r"),
            (r"C:\code\repo2", r"C:\code\repo"),
            (r"C:\code", r"C:\code\r"),
            (r"D:\code\r\x", r"C:\code\r"),
            (r"\\srv\other\r\x", r"\\srv\share\r"),
            (r"\\srv\share\R\x", r"\\srv\share\r"),
            (r"C:\code\r\x", r"\\srv\share\r"),
        ];
        for (path, prefix) in outside {
            assert!(
                !super::windows_canonical_starts_with(path, prefix),
                "{path} in {prefix}"
            );
        }
        // The same path both ways (what `canonical_same` asks on Windows): a picker's
        // folder and a sibling that differs only in case past the drive are not the same.
        let same = |a: &str, b: &str| {
            super::windows_canonical_starts_with(a, b) && super::windows_canonical_starts_with(b, a)
        };
        assert!(same(r"c:\Users\a\Clones", r"C:\Users\a\Clones"));
        assert!(same(r"C:\Users\a\Clones\", "C:/Users/a/Clones"));
        assert!(!same(r"C:\Users\a\clones", r"C:\Users\a\Clones"));
        assert!(!same(r"C:\Users\a\Clones\x", r"C:\Users\a\Clones"));
    }

    /// Git's answer for `core.symlinks` and what it decides: Windows writes a link entry as
    /// a link only when Git says true; unset, an error or junk counts as false there; Unix
    /// never asks.
    #[test]
    fn git_s_symlinks_answer_decides_on_windows_only() {
        let answer = |code: i32, out: &[u8]| super::config_bool(Some((code, out.to_vec())));
        assert_eq!(answer(0, b"true\n"), Some(true));
        assert_eq!(answer(0, b"false\n"), Some(false));
        assert_eq!(answer(1, b""), None);
        assert_eq!(answer(128, b"fatal\n"), None);
        assert_eq!(answer(0, b"yes\n"), None);
        assert_eq!(super::config_bool(None), None);
        for (value, windows) in [(Some(true), true), (Some(false), false), (None, false)] {
            assert_eq!(
                super::links_checked_out_for(true, value),
                windows,
                "{value:?}"
            );
            assert!(super::links_checked_out_for(false, value), "{value:?}");
        }
    }

    #[test]
    fn windows_variable_names_are_compared_upper_cased() {
        for (name, key) in [
            ("Path", "PATH"),
            ("git_dir", "GIT_DIR"),
            ("Git_Trace", "GIT_TRACE"),
            ("ssh_askpass", "SSH_ASKPASS"),
            ("GıT_DIR", "GIT_DIR"),
            ("GIT_CONFIG_KEY_0", "GIT_CONFIG_KEY_0"),
        ] {
            assert_eq!(super::windows_env_name_key(name), key, "{name}");
        }
    }

    #[test]
    #[cfg(unix)]
    fn unix_variable_names_keep_their_case() {
        assert_eq!(super::env_name_key("git_dir"), "git_dir");
        assert!(matches!(
            super::env_name_key("PATH"),
            std::borrow::Cow::Borrowed("PATH")
        ));
    }

    #[test]
    fn a_backslash_separates_where_the_system_says_so() {
        let both: &[char] = &['/', '\\'];
        for rel in [
            r"..\x",
            r"a\..\..\x",
            r"a\.git\config",
            r"a\\b",
            r"a\",
            r"\a",
            r".\a",
        ] {
            assert!(!super::components_allowed(rel, both), "{rel}");
            #[cfg(unix)]
            assert!(
                super::components_allowed(rel, &['/']) || rel.contains("\\\\"),
                "{rel}"
            );
            // Windows: with `/` alone as the separator, the component holding `\` is still
            // refused, by the name rule (`extra_name_rule` refuses the character itself).
            #[cfg(windows)]
            assert!(!super::components_allowed(rel, &['/']), "{rel}");
        }
        for rel in ["a/b.txt", r"a\b.txt", "a/b/c"] {
            assert!(super::components_allowed(rel, both), "{rel}");
        }
        for rel in [
            "../x",
            "a/../x",
            ".git/config",
            "a//b",
            "",
            "a/",
            "A/.GIT/x",
        ] {
            assert!(!super::components_allowed(rel, both), "{rel}");
            assert!(!super::components_allowed(rel, &['/']), "{rel}");
        }
    }

    /// macOS: the rules give today's answers (a `\` is part of a name; nothing Git lists
    /// is refused; a link is a link and the executable bit is compared).
    #[test]
    #[cfg(unix)]
    fn unix_keeps_today_s_answers() {
        assert!(super::path_allowed(r"..\x"));
        assert!(super::path_allowed(
            "a:stream/NUL/con.txt/GIT~1/.git./x. /y "
        ));
        assert!(!super::path_allowed("a/../x"));
        assert!(super::listed_path_allowed("a/../x"));
        assert!(super::system_name_allowed("CON"));
        assert!(super::compares_executable_bit(false));
        assert!(super::links_checked_out(Some(false)));
        assert!(super::links_checked_out(None));
        const { assert!(!super::LINKS_MAY_BE_FILES) };
        assert!(super::canonical_starts_with(
            Path::new("/a/r/x"),
            Path::new("/a/r")
        ));
        assert!(!super::canonical_starts_with(
            Path::new("/a/R/x"),
            Path::new("/a/r")
        ));
        assert!(!super::canonical_starts_with(
            Path::new("/a/r2"),
            Path::new("/a/r")
        ));
        // `==`, as `same_path` on Unix.
        for (a, b) in [
            ("/a/r", "/a/r"),
            ("/a/r/", "/a/r"),
            ("/a/R", "/a/r"),
            ("/a", "/a/r"),
        ] {
            let (a, b) = (Path::new(a), Path::new(b));
            assert_eq!(
                super::canonical_same(a, b),
                super::same_path(a, b),
                "{a:?} {b:?}"
            );
        }
        const { assert!(!super::REFUSES_WITHOUT_HOOKS_PATH) };
        assert!(super::identity_path_rule("//anything"));
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("t");
        std::fs::write(&tool, b"").unwrap();
        assert!(!super::working_file_executable(&tool));
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(super::working_file_executable(&tool));
        assert_eq!(
            super::working_file_executable(&tool),
            super::is_executable(&tool)
        );
        assert!(!super::working_file_executable(Path::new("/no/such/file")));
    }

    #[test]
    fn the_undo_keys_are_put_in_the_sentences() {
        let text = "The newest step changed. Press ⌘Z again.";
        assert!(matches!(
            super::keys_replaced(text, "⌘Z"),
            std::borrow::Cow::Borrowed(t) if t == text
        ));
        assert_eq!(
            super::keys_replaced(text, "Ctrl+Z"),
            "The newest step changed. Press Ctrl+Z again."
        );
        assert_eq!(super::keys_replaced("no keys", "Ctrl+Z"), "no keys");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(super::UNDO_KEYS, "⌘Z");
            assert_eq!(super::with_undo_keys(text), text);
        }
    }

    #[test]
    fn the_hooks_folder_sentence_names_the_folder() {
        let e = super::hooks_folder_not_empty(Path::new("/x/perseus/no-hooks"));
        assert_eq!(e.kind(), std::io::ErrorKind::DirectoryNotEmpty);
        assert_eq!(
            e.to_string(),
            "GitPerseus's empty hooks folder is not empty: /x/perseus/no-hooks"
        );
    }
}

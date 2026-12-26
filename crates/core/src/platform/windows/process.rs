//! Windows: process trees as job objects, and what the rest of `platform` asks of a child
//! process (has it exited, is a process alive, when did this one start, no console window,
//! the exit hook).
//!
//! A tree is one job object per child. A child the runner or the status read starts goes
//! through [`lead_own_group`] / [`lead_own_group_std`], which start it suspended
//! (`CREATE_SUSPENDED`); [`Tree::adopt`] then puts it in a new job and only then resumes its
//! main thread, so everything it ever starts is in the job from its first instruction. std
//! and tokio do not hand out the main thread's handle, so the thread is found with a
//! ToolHelp thread snapshot (the documented way; `NtResumeProcess` is undocumented and not in
//! `windows-sys`). A terminal's shell is started by `portable-pty`, not suspended: it is put
//! in its job as soon as it is adopted, and what it started before that is swept in once
//! (see [`Tree::adopt`]).
//!
//! There is no polite way to ask a Windows process tree to end (no `SIGTERM`, no `SIGHUP`):
//! asking and ending both end the whole job at once (`TerminateJobObject`), so a cancelled
//! Git cannot remove its `index.lock` (the owner's ruling, porting spec Q1).
//!
//! While a [`Tree`] lives, its job ends with this process: the job is made with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, and this process holds its only handle, so if the
//! app dies for any reason the system ends the tree (stronger than Unix, where a killed app
//! leaves its children running). Dropping a [`Tree`] first takes that limit off, so a
//! process the child left running after it was reaped (what a hook started in the
//! background) goes on running, as it does on Unix once the child's group is no longer
//! registered.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, FILETIME, HANDLE,
    INVALID_HANDLE_VALUE, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, GetCurrentProcess,
    GetExitCodeProcess, GetProcessIdOfThread, GetProcessTimes, INFINITE, OpenProcess, OpenThread,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    ResumeThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, TerminateProcess,
    WaitForSingleObject,
};

/// The exit code every process of an ended tree gets.
const ENDED_EXIT_CODE: u32 = 1;

/// How many thread snapshots [`Tree::adopt`] takes before it gives up resuming a child
/// (a snapshot can fail while processes are being created, and the system asks callers to
/// try again).
const RESUME_TRIES: u32 = 5;

/// The pause between two of those snapshots: at most four of them, 20 ms in all.
const RESUME_PAUSE: Duration = Duration::from_millis(5);

/// 100-nanosecond intervals from 1601-01-01 (where `FILETIME` counts from) to 1970-01-01.
const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// A process tree the app ends as one: a job object holding the child and everything it
/// starts. Also a handle to the child itself, held for as long as the tree lives, so the
/// child's process id cannot be given to another process meanwhile ([`child_exited`] and
/// [`wait_child_exited`] open the child by its id) and so a tree with no job can still end
/// its one process.
///
/// Known difference from macOS (left as it is for now; the owner decides): nothing escapes
/// the job, so whatever a child starts ends with it. A program started from the terminal,
/// a GUI app included (`notepad x`, `code .`), is in the shell's job and ends when the tab
/// closes or the app exits; on macOS `open` hands it to launchd and it stays. Git's
/// `fsmonitor--daemon`, if a `git status` that is then ended (its time limit, the app's
/// exit) starts it, ends with that job; on Unix it leaves the group with `setsid`. A
/// daemon started by a run that finishes normally goes on running (see `Drop`).
pub(in crate::platform) struct Tree {
    /// The job holding the child and what it starts; `None` when no job could be made or
    /// the child could not be put in one (the tree is then the one process).
    job: Option<OwnedHandle>,
    /// The child's own process; `None` only when its handle could not be copied.
    process: Option<OwnedHandle>,
}

impl Tree {
    /// The tree of the child `pid`, just spawned. Never fails outward: when no job can be
    /// made or the child cannot be put in one (an old Windows that cannot nest jobs, say),
    /// the tree is the one process.
    ///
    /// A child of the runtime or of std was started suspended ([`lead_own_group`],
    /// [`lead_own_group_std`]; every caller adopts at once): it is put in the job, then
    /// its main thread is resumed, so nothing it starts escapes. If no thread can be
    /// resumed it is ended at once, so its run fails instead of hanging.
    ///
    /// A terminal's shell (`portable-pty` starts it, running) is put in the job here, a
    /// moment after it started; then one ToolHelp process snapshot sweeps into the job
    /// every descendant it started before that (by the parent-id chain, keeping only
    /// processes created after the shell, so a stale parent id cannot pull in a stranger).
    /// The gap left: a descendant that exits its own parent within that moment and is
    /// therefore missing from the chain. A shell does nothing that fast at start.
    pub(in crate::platform) fn adopt(pid: u32, child: crate::platform::Spawned<'_>) -> Tree {
        use crate::platform::Spawned;
        let (handle, suspended): (Option<RawHandle>, bool) = match child {
            Spawned::Tokio(child) => (child.raw_handle(), true),
            Spawned::Std(child) => (Some(AsRawHandle::as_raw_handle(child)), true),
            Spawned::Pty(child) => (portable_pty::Child::as_raw_handle(child), false),
        };
        let process: Option<OwnedHandle> = handle.and_then(duplicate);
        let job: Option<OwnedHandle> = handle.and_then(job_holding);
        if suspended {
            if !resume(pid)
                && let Some(handle) = handle
            {
                // SAFETY: `handle` is the child's, open while the caller holds the child.
                unsafe { TerminateProcess(handle, ENDED_EXIT_CODE) };
            }
        } else if let (Some(job), Some(handle)) = (&job, handle) {
            sweep_descendants(pid, handle, job.as_raw_handle());
        }
        Tree { job, process }
    }

    /// Asks the tree to end. Windows has no polite signal, so this ends the whole job at
    /// once (`TerminateJobObject`), as [`Tree::end`] does.
    pub(in crate::platform) fn ask_to_end(&self) {
        self.terminate();
    }

    /// Ends every process of the tree at once: `TerminateJobObject`.
    pub(in crate::platform) fn end(&self) {
        self.terminate();
    }

    /// True while a process of the tree is running; an exited child does not count (a job
    /// counts only active processes).
    pub(in crate::platform) fn has_live_member(&self) -> bool {
        self.live()
    }

    /// Asks a terminal's tree to end. Windows has no hang-up signal, so this ends the whole
    /// job at once (`TerminateJobObject`), as [`Tree::kill_session`] does; doing nothing
    /// here would only keep the shell alive through the grace period before the kill.
    pub(in crate::platform) fn hang_up_session(&self) {
        self.terminate();
    }

    /// Ends every process of a terminal's tree at once: `TerminateJobObject`.
    pub(in crate::platform) fn kill_session(&self) {
        self.terminate();
    }

    /// True while a process of a terminal's tree is running; an exited shell does not
    /// count.
    pub(in crate::platform) fn session_has_live_member(&self) -> bool {
        self.live()
    }

    /// Ends the job, or the one process when there is no job. Ending what has ended
    /// already does nothing.
    fn terminate(&self) {
        if let Some(job) = &self.job {
            // SAFETY: an open job handle we own.
            unsafe { TerminateJobObject(job.as_raw_handle(), ENDED_EXIT_CODE) };
        } else if let Some(process) = &self.process {
            // SAFETY: an open process handle we own; the process cannot have been replaced
            // by another, since the handle keeps its id.
            unsafe { TerminateProcess(process.as_raw_handle(), ENDED_EXIT_CODE) };
        }
    }

    /// The job's active process count is above zero, or, with no job, the one process
    /// has not exited. False when the system does not answer.
    fn live(&self) -> bool {
        if let Some(job) = &self.job {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let size = std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
            // SAFETY: writes at most `size` bytes into `info`, which we own.
            let ok = unsafe {
                QueryInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size,
                    std::ptr::null_mut(),
                )
            };
            return ok != 0 && info.ActiveProcesses > 0;
        }
        let Some(process) = &self.process else {
            return false;
        };
        // SAFETY: an open process handle we own; a zero wait only looks.
        let waited = unsafe { WaitForSingleObject(process.as_raw_handle(), 0) };
        waited == WAIT_TIMEOUT
    }
}

impl Drop for Tree {
    /// Takes the job's kill-on-close limit off before its handle closes: what still runs
    /// in it goes on running, as on Unix.
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            set_kill_on_close(job, false);
        }
    }
}

/// Owns `handle` when it is one: `None` for the two values Windows calls return for
/// failure (null, and `INVALID_HANDLE_VALUE` from a ToolHelp snapshot). Never call it with
/// `GetCurrentProcess()`'s pseudo handle, which equals `INVALID_HANDLE_VALUE`.
fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: `handle` was just returned by the system, open, and nothing else owns it.
    Some(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// A copy of `handle`, with the same access, owned by us.
fn duplicate(handle: HANDLE) -> Option<OwnedHandle> {
    let mut copy: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process, as source and target; `handle` is open;
    // the call writes one handle into `copy`, which we own.
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            handle,
            GetCurrentProcess(),
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ok == 0 {
        return None;
    }
    owned(copy)
}

/// A new job, with kill-on-close, holding `process`; `None` when the job cannot be made
/// or the process cannot be put in it.
fn job_holding(process: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: no security attributes and no name: both may be null.
    let made: HANDLE = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    let job: OwnedHandle = owned(made)?;
    // Without the limit the tree still works; it only would not end with a crashed app.
    set_kill_on_close(&job, true);
    // SAFETY: two open handles; the child's handle has every access right.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
        return None;
    }
    Some(job)
}

/// Sets the job's only limit, kill-on-close, on or off. True when the system took it.
fn set_kill_on_close(job: &OwnedHandle, on: bool) -> bool {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    if on {
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    }
    let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
    // SAFETY: reads `size` bytes from `info`, which we own.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size,
        )
    };
    ok != 0
}

/// Resumes the threads of process `pid` (one, the main thread, for a child started
/// suspended), taking up to [`RESUME_TRIES`] snapshots. True once a thread was resumed.
fn resume(pid: u32) -> bool {
    for attempt in 0..RESUME_TRIES {
        if attempt > 0 {
            std::thread::sleep(RESUME_PAUSE);
        }
        if resume_threads(pid) {
            return true;
        }
    }
    false
}

/// One ToolHelp thread snapshot: resumes every thread of `pid` in it. `pid` is a child we
/// hold unreaped, so the id is still its own; a thread id is not held, so each opened
/// thread is checked to belong to `pid` before it is resumed (the child may have been ended
/// and its thread's id given to another thread since the snapshot). A thread that was not
/// suspended is left as it was (its suspend count stays zero).
fn resume_threads(pid: u32) -> bool {
    // SAFETY: plain call; the process id is ignored for a thread snapshot.
    let taken: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    let Some(snapshot) = owned(taken) else {
        return false;
    };
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut resumed = false;
    // SAFETY: an open snapshot; `entry` is ours, its size set as the call requires.
    let mut more: bool = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: plain call; a thread that is gone gives null.
            let opened: HANDLE = unsafe {
                OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    entry.th32ThreadID,
                )
            };
            if let Some(thread) = owned(opened)
                // SAFETY: an open thread handle with the query right.
                && unsafe { GetProcessIdOfThread(thread.as_raw_handle()) } == pid
                // SAFETY: an open thread handle with the resume right.
                && unsafe { ResumeThread(thread.as_raw_handle()) } != u32::MAX
            {
                resumed = true;
            }
        }
        // SAFETY: as for `Thread32First`.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    resumed
}

/// Puts into `job` every process descended from the shell `root_pid` (whose handle is
/// `root`) that is running now: one process snapshot, followed down the parent-id chain.
/// A process created before the process its parent id names is skipped: that id belonged
/// to an older process when it was recorded.
fn sweep_descendants(root_pid: u32, root: HANDLE, job: HANDLE) {
    let Some(root_created) = created(root) else {
        return;
    };
    let pairs: Vec<(u32, u32)> = process_parents();
    // Each member with its creation time.
    let mut members: Vec<(u32, u64)> = vec![(root_pid, root_created)];
    let mut next = 0;
    while next < members.len() {
        let (parent, parent_created) = members[next];
        next += 1;
        for &(pid, parent_of) in &pairs {
            if parent_of != parent || members.iter().any(|(member, _)| *member == pid) {
                continue;
            }
            let access = PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
            // SAFETY: plain call; a process that is gone, or not ours to open, gives null.
            let opened: HANDLE = unsafe { OpenProcess(access, 0, pid) };
            let Some(process) = owned(opened) else {
                continue;
            };
            let Some(born) = created(process.as_raw_handle()) else {
                continue;
            };
            if born < parent_created {
                continue;
            }
            // SAFETY: two open handles; the process handle has the rights the call needs.
            unsafe { AssignProcessToJobObject(job, process.as_raw_handle()) };
            members.push((pid, born));
        }
    }
}

/// Every process in the system with its parent's id, from one ToolHelp snapshot; empty
/// when no snapshot can be taken.
fn process_parents() -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    // SAFETY: plain call; the process id is ignored for a process snapshot.
    let taken: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    let Some(snapshot) = owned(taken) else {
        return out;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: an open snapshot; `entry` is ours, its size set as the call requires.
    let mut more: bool = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        out.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as for `Process32FirstW`.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    out
}

/// When the process `process` was created, in 100-nanosecond intervals since 1601-01-01;
/// `None` when the system does not say.
fn created(process: HANDLE) -> Option<u64> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `process` is open with query access; the call writes four FILETIMEs we own.
    let ok = unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

/// When Windows created this process, from `GetProcessTimes`.
pub(in crate::platform) fn process_start_time() -> SystemTime {
    // SAFETY: a pseudo handle for this process; it needs no closing.
    let me: HANDLE = unsafe { GetCurrentProcess() };
    // Reading our own process cannot be refused; a failure here is a broken OS.
    let ticks = created(me).expect("GetProcessTimes could not read this process");
    SystemTime::UNIX_EPOCH + since_unix_epoch(ticks)
}

/// The time from 1970-01-01 to `ticks` (100-nanosecond intervals since 1601-01-01).
fn since_unix_epoch(ticks: u64) -> Duration {
    let ticks = ticks.saturating_sub(UNIX_EPOCH_TICKS);
    Duration::from_secs(ticks / 10_000_000) + Duration::from_nanos((ticks % 10_000_000) * 100)
}

/// Whether process `pid` is running now: it can be opened and has not exited, or it
/// exists but this user may not open it (`ERROR_ACCESS_DENIED`). Unlike a Unix zombie, a
/// process that has exited but is still held open by a handle does not count.
pub(in crate::platform) fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: plain call; a process that is gone gives null.
    let opened: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let Some(process) = owned(opened) else {
        return io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32);
    };
    let mut code: u32 = 0;
    // SAFETY: an open process handle with query access; writes one integer we own.
    let ok = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) };
    ok != 0 && code == STILL_ACTIVE as u32
}

/// Whether the child `pid` has exited. Waiting for a Windows child does not free its id;
/// closing the last handle to it does, and its [`Tree`] holds one for as long as the tree
/// lives, so the id is still this child's. An error when no process has that id any more.
pub(in crate::platform) fn child_exited(pid: u32) -> io::Result<bool> {
    let process = open_to_wait(pid)?;
    // SAFETY: an open process handle with the wait right; a zero wait only looks.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Blocks until the child `pid` has exited (see [`child_exited`]). Returns at once with an
/// error when no process has that id any more.
pub(in crate::platform) fn wait_child_exited(pid: u32) -> io::Result<()> {
    let process = open_to_wait(pid)?;
    // SAFETY: an open process handle with the wait right.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) } {
        WAIT_OBJECT_0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Process `pid`, opened only to wait for it.
fn open_to_wait(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: plain call; a process that is gone gives null.
    let opened: HANDLE = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    owned(opened).ok_or_else(io::Error::last_os_error)
}

/// The creation flags of a child that leads a tree of its own: no console window, a
/// console process group of its own (so a console break could reach it later), and
/// suspended until [`Tree::adopt`] has put it in its job.
const OWN_GROUP_FLAGS: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_SUSPENDED;

/// Starts a child of the async runtime with no console window, in a console process group
/// of its own, suspended: it runs only once [`Tree::adopt`] (through
/// [`crate::platform::ChildGroup::adopt`]) has put it in its job, so adopt it at once.
/// Sets the command's creation flags, replacing any set before.
pub(in crate::platform) fn lead_own_group(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(OWN_GROUP_FLAGS);
}

/// [`lead_own_group`] for a child run without the async runtime; adopt it at once with
/// [`crate::platform::ChildGroup::adopt_std`].
pub(in crate::platform) fn lead_own_group_std(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(OWN_GROUP_FLAGS);
}

/// Starts a child with no console window (`CREATE_NO_WINDOW`): a GUI app's console child
/// would otherwise open one. Sets the command's creation flags, replacing any set before.
pub(in crate::platform) fn no_console(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// [`no_console`] for a child of the async runtime.
pub(in crate::platform) fn no_console_tokio(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

unsafe extern "C" {
    /// The C runtime's `atexit`: registers a function to run when the process exits
    /// through `exit` or returns from `main`.
    fn atexit(hook: extern "C" fn()) -> std::ffi::c_int;
}

/// Registers `hook` with the C runtime's `atexit`. It runs when `main` returns (the C
/// runtime's `exit`), as under `cargo test`. In the app it never runs: the event loop ends
/// with `std::process::exit`, which on Windows is `ExitProcess`, and that skips the C
/// runtime's `atexit` table. There the exit work runs only through the app's own call at
/// the end of `RunEvent::Exit` (`src-tauri/src/lib.rs`); a second run finds nothing left.
pub(in crate::platform) fn at_exit(hook: extern "C" fn()) {
    // SAFETY: registers a plain function; it is called once, at exit.
    unsafe { atexit(hook) };
}

#[cfg(all(test, windows))]
mod tests {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant, SystemTime};

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};

    use super::Tree;
    use crate::platform::Spawned;

    /// A `cmd.exe` that runs `ping` (its child, our grandchild) for about a minute, with
    /// no network: the loopback address only.
    fn pinger() -> Command {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c", "ping -n 60 127.0.0.1 >NUL"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    }

    /// True once `done` says so, looking every 20 ms for up to `limit`.
    fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if done() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The id of a process descended from `root` whose program file is `name` (case
    /// ignored), from one snapshot.
    fn descendant_named(root: u32, name: &str) -> Option<u32> {
        // SAFETY: plain call.
        let taken: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        let snapshot = super::owned(taken)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut all: Vec<(u32, u32, String)> = Vec::new();
        // SAFETY: an open snapshot; `entry` is ours, its size set.
        let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(260);
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, exe));
            // SAFETY: as above.
            more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
        }
        let mut tree = vec![root];
        let mut next = 0;
        while next < tree.len() {
            let parent = tree[next];
            next += 1;
            for (pid, parent_of, exe) in &all {
                if *parent_of == parent && !tree.contains(pid) {
                    if exe.eq_ignore_ascii_case(name) {
                        return Some(*pid);
                    }
                    tree.push(*pid);
                }
            }
        }
        None
    }

    /// Ends process `pid` directly (clean-up after a test whose tree no longer ends it).
    fn end_process(pid: u32) {
        // SAFETY: plain call.
        let opened: HANDLE = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
        if let Some(process) = super::owned(opened) {
            // SAFETY: an open process handle with the terminate right.
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        }
    }

    /// Runs `call` on a thread of its own and fails the test unless it returns within 10 s,
    /// so a wait with no limit of its own can never hang the suite.
    fn bounded<T: Send + 'static>(call: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(call());
        });
        rx.recv_timeout(Duration::from_secs(10))
            .expect("the call did not return within 10 s")
    }

    /// Waits for `child`, bounded; gives it back.
    fn reap(child: std::process::Child) -> std::process::Child {
        bounded(move || {
            let mut child = child;
            child.wait().unwrap();
            child
        })
    }

    /// A tree that is ended when dropped, so a failing test leaves no `ping` behind (a
    /// plain `Tree`'s drop leaves its processes running).
    struct Ending(Option<Tree>);

    impl Ending {
        /// The tree.
        fn tree(&self) -> &Tree {
            self.0.as_ref().unwrap()
        }

        /// The tree, no longer ended on drop.
        fn release(mut self) -> Tree {
            self.0.take().unwrap()
        }
    }

    impl Drop for Ending {
        fn drop(&mut self) {
            if let Some(tree) = &self.0 {
                tree.end();
            }
        }
    }

    /// A `pinger`, started through `lead_own_group_std` and adopted.
    fn adopted_pinger() -> (std::process::Child, Ending) {
        let mut cmd = pinger();
        super::lead_own_group_std(&mut cmd);
        let child = cmd.spawn().unwrap();
        let tree = Tree::adopt(child.id(), Spawned::Std(&child));
        (child, Ending(Some(tree)))
    }

    /// The `ping` that `root` started, once it shows (up to 20 s).
    fn ping_of(root: u32) -> u32 {
        let mut found = None;
        assert!(
            within(Duration::from_secs(20), || {
                found = descendant_named(root, "ping.exe");
                found.is_some()
            }),
            "the child never ran ping (not resumed?)"
        );
        found.unwrap()
    }

    #[test]
    fn ending_a_tree_ends_the_child_and_its_grandchild() {
        let (child, tree) = adopted_pinger();
        let pid = child.id();
        let grandchild = ping_of(pid);
        assert!(tree.tree().has_live_member());
        assert!(super::process_alive(grandchild));
        assert!(!super::child_exited(pid).unwrap());

        tree.tree().end();
        assert!(within(Duration::from_secs(10), || !tree
            .tree()
            .has_live_member()));
        assert!(within(Duration::from_secs(10), || !super::process_alive(
            grandchild
        )));
        // Exited, not yet reaped, and seen as exited again and again.
        assert!(super::child_exited(pid).unwrap());
        assert!(super::child_exited(pid).unwrap());
        bounded(move || super::wait_child_exited(pid)).unwrap();
        let child = reap(child);
        // Waiting freed nothing: the tree still holds the child, so its id is its own.
        assert!(super::child_exited(pid).unwrap());
        drop(child);
    }

    #[test]
    fn asking_a_tree_to_end_ends_it_at_once() {
        let (child, tree) = adopted_pinger();
        ping_of(child.id());
        tree.tree().ask_to_end();
        assert!(within(Duration::from_secs(10), || !tree
            .tree()
            .has_live_member()));
        drop(reap(child));
    }

    #[test]
    fn dropping_a_tree_leaves_what_still_runs_in_it_running() {
        let (mut child, tree) = adopted_pinger();
        let grandchild = ping_of(child.id());
        drop(tree.release());
        std::thread::sleep(Duration::from_millis(300));
        let survived = super::process_alive(grandchild);
        end_process(grandchild);
        let _ = child.kill();
        drop(reap(child));
        assert!(survived, "closing the job ended its processes");
    }

    #[test]
    fn a_terminal_shell_and_what_it_started_end_with_its_tree() {
        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = portable_pty::CommandBuilder::new("cmd.exe");
        cmd.args(["/d", "/c", "ping -n 60 127.0.0.1 >NUL"]);
        let child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);
        let pid = child.process_id().unwrap();
        let tree = Ending(Some(Tree::adopt(pid, Spawned::Pty(&*child))));
        // The pseudo console asks where the cursor is and waits for the answer.
        let mut reader = super::super::pty::pty_reader_fd(&*pair.master).unwrap();
        let mut writer = super::super::pty::pty_writer_fd(&*pair.master).unwrap();
        let (mut seen, mut answered, mut buf) = (Vec::new(), false, [0u8; 4096]);
        let mut grandchild = None;
        assert!(within(Duration::from_secs(20), || {
            if let Ok(Some(n)) = reader.read_within(&mut buf, Duration::from_millis(10)) {
                seen.extend_from_slice(&buf[..n]);
            }
            if !answered && seen.windows(4).any(|w| w == b"\x1b[6n") {
                writer.write_all(b"\x1b[1;1R").unwrap();
                answered = true;
            }
            grandchild = descendant_named(pid, "ping.exe");
            grandchild.is_some()
        }));
        let grandchild = grandchild.unwrap();
        assert!(tree.tree().session_has_live_member());

        tree.tree().hang_up_session();
        assert!(within(Duration::from_secs(10), || !tree
            .tree()
            .session_has_live_member()));
        assert!(within(Duration::from_secs(10), || !super::process_alive(
            grandchild
        )));
        let _child = bounded(move || {
            let mut child = child;
            let _ = child.wait();
            child
        });
        // The reader goes first, so its pump drains freely; closing the pseudo console
        // then happens on a thread of its own.
        drop(reader);
        drop(writer);
        super::super::pty::drop_master(pair.master);
    }

    #[test]
    fn this_process_is_alive_and_an_ended_one_is_not() {
        assert!(super::process_alive(std::process::id()));
        assert!(!super::process_alive(0));
        let child = Command::new("cmd.exe")
            .args(["/d", "/c", "exit 0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let child = reap(child);
        // Exited, though still held open by `child`: not running. (Once `child` is
        // dropped, the id may be given to another process at once: not asked.)
        assert!(!super::process_alive(pid));
        drop(child);
    }

    #[test]
    fn this_process_started_before_now_and_today() {
        let started = super::process_start_time();
        let now = SystemTime::now();
        assert!(started <= now);
        assert!(now.duration_since(started).unwrap() < Duration::from_secs(24 * 3600));
    }

    #[test]
    fn filetime_ticks_convert_to_unix_time() {
        assert_eq!(
            super::since_unix_epoch(super::UNIX_EPOCH_TICKS),
            Duration::ZERO
        );
        assert_eq!(
            super::since_unix_epoch(super::UNIX_EPOCH_TICKS + 10_000_000 + 5),
            Duration::from_secs(1) + Duration::from_nanos(500)
        );
        assert_eq!(super::since_unix_epoch(0), Duration::ZERO);
    }
}

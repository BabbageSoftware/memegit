//! Unix specifics: locating Git, starting children in their own session, and
//! ending a child together with everything it started. Also the terminal's descriptors,
//! the credential-prompt socket (a folder only this user can enter, a socket of mode
//! 0600, and a peer accepted only when it runs as this user), private files and folders,
//! and the system's random bytes.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Every place `git` may be, in search order, without duplicates: `PATH` first, then
/// `fallbacks` (the system's install locations, in order).
pub(super) fn git_candidates_with(fallbacks: &[&str]) -> Vec<PathBuf> {
    let from_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|dir| dir.join("git"))
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for candidate in from_path
        .into_iter()
        .chain(fallbacks.iter().map(PathBuf::from))
    {
        if candidate.is_absolute() && !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

/// A regular file with an execute bit set.
pub(super) fn is_executable(path: &Path) -> bool {
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Execute bits on where the file can be read (as Git checks an executable out), or off.
pub(super) fn set_executable(path: &Path, on: bool) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mode = meta.permissions().mode() & 0o7777;
    let mode = match on {
        true => mode | ((mode & 0o444) >> 2),
        false => mode & !0o111,
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// A symbolic link at `at` to `target`, its bytes as given.
pub(super) fn make_symlink(target: &[u8], at: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), at)
}

/// Device and inode of the folder at `path`, not following a symbolic link.
pub(super) fn dir_identity(path: &Path) -> super::DirIdentity {
    use std::os::unix::fs::MetadataExt;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => super::DirIdentity::Folder(meta.dev(), meta.ino()),
        _ => super::DirIdentity::NotAFolder,
    }
}

/// A program that answers nothing and exits non-zero, for prompts no one may answer.
const NO_ANSWER: &str = "/usr/bin/false";

/// [`super::no_answer_program`]: `/usr/bin/false`.
pub(super) fn no_answer_program() -> PathBuf {
    PathBuf::from(NO_ANSWER)
}

/// The program that copies a file, by its full path.
pub(super) const COPY_PROGRAM: &str = "/bin/cp";
/// The program that prints a file, by its full path.
pub(super) const CAT_PROGRAM: &str = "/bin/cat";
/// The program that picks a line out of a file, by its full path.
pub(super) const SED_PROGRAM: &str = "/usr/bin/sed";

/// Starts `shell -ilc script` with stdout piped, in a session of its own so it has no
/// terminal to wait on and [`kill_group`] reaches everything it starts.
pub(super) fn spawn_login_shell(shell: &Path, script: &str) -> io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(shell);
    cmd.arg("-ilc")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: `setsid` is async-signal-safe and touches no memory of this process.
    unsafe { cmd.pre_exec(new_session) };
    cmd.spawn()
}

/// Makes a child the leader of a new session and process group, detached from any
/// terminal: nothing it starts can read a terminal, and [`kill_group`] reaches it all.
pub(super) fn lead_own_group(cmd: &mut tokio::process::Command) {
    // SAFETY: as in `spawn_login_shell`.
    unsafe { cmd.pre_exec(new_session) };
}

/// Makes a child run without the async runtime the leader of a new process group, so
/// [`kill_group`] reaches it and everything it starts. `process_group`, not a new session
/// through `pre_exec`: std then still starts it with `posix_spawn`, not `fork` + `exec`.
pub(super) fn lead_own_group_std(cmd: &mut std::process::Command) {
    cmd.process_group(0);
}

/// A process tree the app ends as one. On Unix: the process group led by a child started
/// in a group (or session) of its own, named by the leader's id, which is also the group's
/// (and the session's). Callers act on it only while the leader is unreaped, so the id is
/// still that group's.
pub(super) struct Tree(u32);

impl Tree {
    /// The tree of the child `pid`, just spawned, which leads a process group (and, for a
    /// terminal or the probe, a session) of its own: on Unix the id names it all, so the
    /// child itself is not needed.
    pub(super) fn adopt(pid: u32, _child: super::Spawned<'_>) -> Tree {
        Tree(pid)
    }

    /// Asks every process of the group to end: `SIGTERM`.
    pub(super) fn ask_to_end(&self) {
        terminate_group(self.0);
    }

    /// Ends every process of the group at once: `SIGKILL`.
    pub(super) fn end(&self) {
        kill_group(self.0);
    }

    /// True while a process of the group, other than an exited leader, is running.
    pub(super) fn has_live_member(&self) -> bool {
        group_has_live_member(self.0)
    }

    /// Asks every process group of the session to end: `SIGHUP` and `SIGCONT`.
    pub(super) fn hang_up_session(&self) {
        hang_up_session(self.0);
    }

    /// Ends every process group of the session at once: `SIGKILL`.
    pub(super) fn kill_session(&self) {
        kill_session(self.0);
    }

    /// True while a process of the session, other than an exited leader, is running.
    pub(super) fn session_has_live_member(&self) -> bool {
        session_has_live_member(self.0)
    }
}

/// Sends `SIGKILL` to every process in the group led by `pid`.
fn kill_group(pid: u32) {
    signal_group(pid, libc::SIGKILL);
}

/// Sends `SIGTERM` to every process in the group led by `pid`.
fn terminate_group(pid: u32) {
    signal_group(pid, libc::SIGTERM);
}

/// Sends `signal` to the group led by `pid`; a group already gone is no error. Callers
/// send it only while the leader is unreaped, so the id is still that group's.
fn signal_group(pid: u32, signal: libc::c_int) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: plain system call; a group that no longer exists is reported as ESRCH.
    unsafe { libc::killpg(pid, signal) };
}

/// True while some process in the group led by `pid` can still be signalled: a
/// group holding only its exited, unreaped leader answers `EPERM`, an empty one `ESRCH`.
fn group_has_live_member(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: plain system call; signal 0 only checks that a target exists.
    unsafe { libc::killpg(pid, 0) == 0 }
}

/// The process groups of every process in the session led by `leader`, the leader's own
/// group first. An interactive shell puts each job in a group of its own, so ending its
/// group alone would leave its jobs running.
///
/// Each group id comes from a process of the session at the time it was read; a group
/// that empties and whose id is given to another group in the instant before it is
/// signalled is the one race left, and it needs a process id to be reused within
/// microseconds.
fn session_groups(leader: u32) -> Vec<libc::pid_t> {
    let Ok(leader) = libc::pid_t::try_from(leader) else {
        return Vec::new();
    };
    let mut groups = vec![leader];
    for pid in all_pids() {
        // SAFETY: plain system calls; a process that is gone answers -1.
        if pid == leader || unsafe { libc::getsid(pid) } != leader {
            continue;
        }
        // SAFETY: as above.
        let group = unsafe { libc::getpgid(pid) };
        if group > 0 && !groups.contains(&group) {
            groups.push(group);
        }
    }
    groups
}

/// Every process id in the system, as far as this user may list them.
#[cfg(target_os = "macos")]
fn all_pids() -> Vec<libc::pid_t> {
    super::macos::all_pids()
}

/// Every process id in the system, read from `/proc`; not compiled on macOS.
#[cfg(not(target_os = "macos"))]
fn all_pids() -> Vec<libc::pid_t> {
    std::fs::read_dir("/proc")
        .map(|dir| {
            dir.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Asks every process group of the session led by `leader` to end: `SIGHUP`, as when
/// a terminal closes (an interactive shell ignores `SIGTERM`), then `SIGCONT`, so a
/// stopped job wakes to receive it.
fn hang_up_session(leader: u32) {
    for group in session_groups(leader) {
        // SAFETY: plain system calls; a group that no longer exists answers ESRCH.
        unsafe {
            libc::killpg(group, libc::SIGHUP);
            libc::killpg(group, libc::SIGCONT);
        }
    }
}

/// Sends `SIGKILL` to every process group of the session led by `leader`.
fn kill_session(leader: u32) {
    for group in session_groups(leader) {
        // SAFETY: as in `hang_up_session`.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
}

/// True while a process of the session led by `leader`, other than an exited leader,
/// is running.
fn session_has_live_member(leader: u32) -> bool {
    session_groups(leader)
        .into_iter()
        .any(|group| group_has_live_member(group as u32))
}

/// A descriptor of a pseudo-terminal's master side, of its own: closed on drop.
pub(super) struct PtyFd(std::fs::File);

/// [`super::pty_reader`]'s descriptor: a new one for `master` ([`pty_fd`]).
pub(super) fn pty_reader_fd(master: &dyn portable_pty::MasterPty) -> io::Result<PtyFd> {
    pty_fd(master)
}

/// [`super::pty_writer`]'s descriptor: a new one for `master` ([`pty_fd`]).
pub(super) fn pty_writer_fd(master: &dyn portable_pty::MasterPty) -> io::Result<PtyFd> {
    pty_fd(master)
}

/// How long each read of the terminal's last output waits once the shell has exited: none,
/// since the kernel holds everything the shell wrote by the time its exit is seen.
pub(super) const EXIT_DRAIN_WAIT: std::time::Duration = std::time::Duration::ZERO;

/// Drops a terminal's master side here and now: closing it never waits on Unix.
pub(super) fn drop_master(master: Box<dyn portable_pty::MasterPty + Send>) {
    drop(master);
}

/// A new descriptor for `master`, closed in children.
fn pty_fd(master: &dyn portable_pty::MasterPty) -> io::Result<PtyFd> {
    use std::os::fd::FromRawFd;
    let fd = master
        .as_raw_fd()
        .ok_or_else(|| io::Error::other("the terminal has no descriptor"))?;
    // SAFETY: plain system call; the new descriptor is ours alone.
    let new = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if new == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `new` is an open descriptor nothing else owns.
    Ok(PtyFd(unsafe { std::fs::File::from_raw_fd(new) }))
}

impl PtyFd {
    /// Waits up to `wait` for something to read; `Ok(None)` if nothing came. `Ok(0)`
    /// or an error once the other side has closed.
    pub(super) fn read_within(
        &mut self,
        buf: &mut [u8],
        wait: std::time::Duration,
    ) -> io::Result<Option<usize>> {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = libc::c_int::try_from(wait.as_millis()).unwrap_or(libc::c_int::MAX);
        // SAFETY: one `pollfd` we own.
        match unsafe { libc::poll(&mut poll, 1, ms) } {
            -1 => Err(io::Error::last_os_error()),
            0 => Ok(None),
            // Readable, hung up or failed: the read says which.
            _ => self.0.read(buf).map(Some),
        }
    }

    /// Waits for something to read, with no time limit, or until `wake` is readable (a
    /// byte from [`wake_pipe`]'s other end, which is read and dropped): `Ok(None)` when
    /// woken. `Ok(0)` or an error once the other side has closed.
    pub(super) fn read_or_woken(
        &mut self,
        buf: &mut [u8],
        wake: &std::fs::File,
    ) -> io::Result<Option<usize>> {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let mut polls = [
            libc::pollfd {
                fd: self.0.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: two `pollfd`s we own; -1 waits with no time limit.
        if unsafe { libc::poll(polls.as_mut_ptr(), 2, -1) } == -1 {
            return Err(io::Error::last_os_error());
        }
        if polls[1].revents != 0 {
            let mut drop_it = [0u8; 16];
            let _ = (&*wake).read(&mut drop_it);
            return Ok(None);
        }
        if polls[0].revents != 0 {
            return self.0.read(buf).map(Some);
        }
        Ok(None)
    }
}

/// The write end of [`wake_pipe`]: what [`super::PtyWaker`] holds.
pub(super) type Waker = std::fs::File;
/// The read end of [`wake_pipe`]: what [`super::PtyWake`] holds.
pub(super) type Wake = std::fs::File;

/// Wakes the reader polling `waker`'s pipe once: one byte, never blocking (the pipe is
/// non-blocking; a full pipe already wakes it).
pub(super) fn wake(waker: &Waker) {
    use std::io::Write;
    let _ = (&*waker).write(&[1]);
}

/// A pipe whose read end a reader polls beside its terminal ([`PtyFd::read_or_woken`]) and
/// whose write end wakes it; both ends non-blocking and closed in children.
pub(super) fn wake_pipe() -> io::Result<(std::fs::File, std::fs::File)> {
    use std::os::fd::FromRawFd;
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: plain system call filling `fds`, which we own.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both descriptors were just opened and nothing else owns them.
    let (read, write) = unsafe {
        (
            std::fs::File::from_raw_fd(fds[0]),
            std::fs::File::from_raw_fd(fds[1]),
        )
    };
    for fd in fds {
        // SAFETY: plain system calls on descriptors we own.
        let ok = unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != -1
                && libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) != -1
        };
        if !ok {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((read, write))
}

impl io::Write for PtyFd {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Whether the child `pid` of this process has exited, without reaping it: an exited
/// child stays a zombie, so its process id (and group id) is not given to another
/// process until it is waited for. An error when `pid` is no child to wait for (it has
/// been reaped already).
pub(super) fn child_exited(pid: u32) -> io::Result<bool> {
    let id = libc::id_t::try_from(pid).map_err(io::Error::other)?;
    // SAFETY: `siginfo_t` is plain data; all-zero is a valid value.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    retry_interrupted(|| {
        // SAFETY: plain system call writing into `info`, which we own.
        if unsafe { libc::waitid(libc::P_PID, id, &mut info, options) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })?;
    // With WNOHANG, a child still running leaves `info` zeroed.
    Ok(info.si_signo != 0)
}

/// Blocks until the child `pid` of this process has exited, without reaping it (see
/// [`child_exited`]). Returns at once with an error when `pid` is no child to wait for
/// (it has been reaped already).
pub(super) fn wait_child_exited(pid: u32) -> io::Result<()> {
    let id = libc::id_t::try_from(pid).map_err(io::Error::other)?;
    // SAFETY: `siginfo_t` is plain data; all-zero is a valid value.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    retry_interrupted(|| {
        // SAFETY: plain system call writing into `info`, which we own.
        if unsafe { libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOWAIT) } == -1
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })
}

/// Whether process `pid` exists: signal 0 reaches it, or it exists but belongs to
/// another user (`EPERM`).
pub(super) fn process_alive(pid: u32) -> bool {
    let Ok(id) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if id <= 0 {
        return false;
    }
    // SAFETY: signal 0 sends nothing; it only checks that the process exists.
    if unsafe { libc::kill(id, 0) } == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Runs `call` again for as long as a signal interrupts it (`EINTR`), so an interrupted
/// call is never mistaken for a failure: a child would then be dropped unreaped.
fn retry_interrupted<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match call() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

/// [`super::record_native_crashes`]: nothing; the system keeps its own crash report (macOS:
/// `~/Library/Logs/DiagnosticReports`). `_log` is closed.
pub(super) fn record_native_crashes(_log: std::fs::File) {}

/// [`super::module_base`]: `None`; the system's crash report gives the load addresses.
pub(super) fn module_base() -> Option<usize> {
    None
}

/// Runs `hook` when this process exits through `exit` (which is how the app's event
/// loop ends) or returns from `main`; not when a signal ends it.
pub(super) fn at_exit(hook: extern "C" fn()) {
    // SAFETY: registers a plain function; it is called once, at exit.
    unsafe { libc::atexit(hook) };
}

/// Makes the calling process the leader of a new session and process group. Run in a
/// child between `fork` and `exec`, so it may only make async-signal-safe calls.
fn new_session() -> io::Result<()> {
    // SAFETY: plain system call, run in the child between fork and exec.
    if unsafe { libc::setsid() } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The prompt transport: a Unix domain socket.
pub(super) type Listener = std::os::unix::net::UnixListener;
/// One connection on the prompt socket.
pub(super) type Stream = std::os::unix::net::UnixStream;

/// The longest socket path the kernel accepts, in bytes, not counting the final NUL
/// (`sizeof(sockaddr_un.sun_path) - 1`).
pub(super) const MAX_SOCKET_PATH: usize = {
    // SAFETY: `sockaddr_un` is plain data; all-zero is a valid value.
    let addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_path.len() - 1
};

/// Makes `dir` a folder only this user can enter: created with mode 0700 if missing;
/// an existing one must be a real folder (not a link) owned by this user, and is set
/// to 0700.
pub(super) fn make_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(io::Error::other("it is not a folder"));
    }
    // SAFETY: plain system call with no arguments.
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::other("it belongs to another user"));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Creates a new folder at `path`, mode 0700; fails if anything is already there.
pub(super) fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

/// Creates a new file at `path` with mode 0600 (never through a link: it must not exist)
/// and writes `bytes` to it.
pub(super) fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)
}

/// Removes whatever is at `path` (a socket left by a crashed run) and listens on a
/// new socket there, readable and writable by this user only.
pub(super) fn listen(path: &Path) -> io::Result<Listener> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = Listener::bind(path)?;
    // The folder is 0700, so nobody else can reach the socket in between.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Connects to the socket at `path`: the hub at shutdown, to wake its own accept loop, and
/// tests acting as the helper.
pub(super) fn connect(path: &Path) -> io::Result<Stream> {
    Stream::connect(path)
}

/// [`super::listener_gone`]: never on Unix. A socket that accepts can always accept again; an
/// accept error here is transient (the hub waits and retries).
pub(super) fn listener_gone(_error: &io::Error) -> bool {
    false
}

/// True when the process at the other end of `stream` runs as this user.
pub(super) fn peer_is_same_user(stream: &Stream) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: plain system call with no arguments.
    let me = unsafe { libc::geteuid() };
    peer_uid(stream.as_raw_fd()) == Some(me)
}

/// The user id of the process at the other end of socket `fd` (`SO_PEERCRED`); `None`
/// when the system does not say.
#[cfg(target_os = "linux")]
fn peer_uid(fd: libc::c_int) -> Option<libc::uid_t> {
    // SAFETY: `ucred` is plain data; getsockopt writes at most `len` bytes into it.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(cred.uid)
}

/// The user id of the process at the other end of socket `fd` (`getpeereid`); `None`
/// when the system does not say.
#[cfg(not(target_os = "linux"))]
fn peer_uid(fd: libc::c_int) -> Option<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: plain system call writing two integers we own.
    let rc = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
    (rc == 0).then_some(uid)
}

/// Fills `buf` from the operating system's secure random generator.
pub(super) fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    // getentropy gives at most 256 bytes per call.
    for chunk in buf.chunks_mut(256) {
        // SAFETY: writes exactly `chunk.len()` bytes into memory we own.
        if unsafe { libc::getentropy(chunk.as_mut_ptr().cast(), chunk.len()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// [`super::NULL_DEVICE`]: `/dev/null`.
pub(super) const NULL_DEVICE: &str = "/dev/null";

/// [`super::no_hooks_path`]: `/dev/null`, which is not a folder, so Git finds no hook in it
/// and none can be planted there.
pub(super) fn no_hooks_path() -> io::Result<PathBuf> {
    Ok(PathBuf::from(NULL_DEVICE))
}

/// [`super::canonical`]: `realpath`, through `std::fs::canonicalize`.
pub(super) fn canonical(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// [`super::same_path`]: `Path`'s own equality (component-wise, case counts).
pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    a == b
}

/// [`super::path_starts_with`]: `Path::starts_with` (whole components, case counts).
pub(super) fn path_starts_with(path: &Path, prefix: &Path) -> bool {
    path.starts_with(prefix)
}

/// [`super::name_allowed`]'s rule beyond the common one: none on Unix, where every other
/// byte but `/` and NUL may be in a name.
pub(super) fn extra_name_rule(_name: &str) -> bool {
    true
}

/// [`super::stat_fields`]: every field, from `lstat`'s record (`MetadataExt`).
pub(super) fn stat_fields(meta: &std::fs::Metadata) -> super::StatFields {
    use std::os::unix::fs::MetadataExt;
    super::StatFields {
        size: meta.len(),
        mtime: (meta.mtime(), meta.mtime_nsec()),
        ctime: (meta.ctime(), meta.ctime_nsec()),
        ino: Some(meta.ino()),
        uid: Some(meta.uid()),
        gid: Some(meta.gid()),
    }
}

/// [`super::shell_word_path`]: the path's text, when it is UTF-8.
pub(super) fn shell_word_path(path: &Path) -> Option<String> {
    path.to_str().map(str::to_string)
}

/// [`super::prompt_endpoint`]: the socket `name` inside the private folder `dir`.
pub(super) fn prompt_endpoint(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

/// [`super::process_env`]: every variable whose name and value are UTF-8, as they are; the
/// others are left out.
pub(super) fn process_env() -> std::collections::HashMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// [`super::program_in`]: `dir/name`, when it is an executable file ([`is_executable`]).
pub(super) fn program_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    is_executable(&path).then_some(path)
}

/// [`super::replace_keeping_attributes`]: `rename(2)`; the caller copied the attributes onto
/// `temp` before.
pub(super) fn replace_keeping_attributes(temp: &Path, target: &Path) -> io::Result<()> {
    std::fs::rename(temp, target)
}

/// [`super::rename_over`]: `rename(2)`, which replaces the name `to`, a link included.
pub(super) fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

/// [`super::no_console`]: nothing; a Unix child opens no window.
pub(super) fn no_console(_cmd: &mut std::process::Command) {}

/// [`super::no_console_tokio`]: nothing; a Unix child opens no window.
pub(super) fn no_console_tokio(_cmd: &mut tokio::process::Command) {}

/// [`super::compares_executable_bit`]: always; the undo's checks compared it before
/// `core.fileMode` was read, and a repository may set it false on Unix too.
pub(super) fn compares_executable_bit(_file_mode: bool) -> bool {
    true
}

/// [`super::working_file_executable`]: the mode's executable bits ([`is_executable`]).
pub(super) fn working_file_executable(path: &Path) -> bool {
    is_executable(path)
}

/// [`super::LINKS_MAY_BE_FILES`]: no; a link entry is always a link on Unix.
pub(super) const LINKS_MAY_BE_FILES: bool = false;

/// [`super::MAKING_LINKS_MAY_BE_REFUSED`]: no; any user may make a link on Unix.
pub(super) const MAKING_LINKS_MAY_BE_REFUSED: bool = false;

/// [`super::canonical_starts_with`]: `Path::starts_with` (whole components, case counts).
pub(super) fn canonical_starts_with(path: &Path, prefix: &Path) -> bool {
    path.starts_with(prefix)
}

/// [`super::canonical_same`]: `==`, as [`same_path`].
pub(super) fn canonical_same(a: &Path, b: &Path) -> bool {
    a == b
}

/// [`super::listed_path_matches`]: byte for byte.
pub(super) fn listed_path_matches(listed: &str, asked: &str) -> bool {
    listed == asked
}

/// [`super::path_allowed`]'s separators: `/` only; `\` is a character of a name on Unix.
pub(super) const NAME_SEPARATORS: &[char] = &['/'];

/// [`super::listed_path_allowed`]: every path Git lists; Git refuses `..`, `.git` and empty
/// components itself, and nothing else is special on Unix.
pub(super) fn listed_path_allowed(_rel: &str) -> bool {
    true
}

/// [`super::env_name_key`]: the name as it is; names are case-sensitive on Unix.
pub(super) fn env_name_key(name: &str) -> std::borrow::Cow<'_, str> {
    std::borrow::Cow::Borrowed(name)
}

/// [`super::identity_path_rule`]: nothing beyond the caller's own check.
pub(super) fn identity_path_rule(_text: &str) -> bool {
    true
}

/// [`super::REFUSES_WITHOUT_HOOKS_PATH`]: no; `/dev/null` cannot fail, and a sign-in run
/// that could not get it would start plain, as before.
pub(super) const REFUSES_WITHOUT_HOOKS_PATH: bool = false;

#[cfg(test)]
mod tests {
    use std::io;

    /// The terminal reader's wait has no timer: it returns for output or
    /// for a wake, never on its own.
    #[test]
    fn read_or_woken_waits_without_a_timer_until_output_or_a_wake() {
        use std::io::Write;
        let (out_read, out_write) = super::wake_pipe().unwrap();
        let (wake_read, wake_write) = super::wake_pipe().unwrap();
        let mut reader = super::PtyFd(out_read);
        let mut buf = [0u8; 16];

        let waker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            (&wake_write).write_all(&[1]).unwrap();
            wake_write
        });
        let started = std::time::Instant::now();
        assert!(matches!(
            reader.read_or_woken(&mut buf, &wake_read),
            Ok(None)
        ));
        assert!(started.elapsed() >= std::time::Duration::from_millis(350));
        let wake_write = waker.join().unwrap();

        (&out_write).write_all(b"hi").unwrap();
        assert!(matches!(
            reader.read_or_woken(&mut buf, &wake_read),
            Ok(Some(2))
        ));
        // The wake was used up: the next wait sees only the closed output.
        drop(out_write);
        assert!(matches!(
            reader.read_or_woken(&mut buf, &wake_read),
            Ok(Some(0))
        ));
        drop(wake_write);
    }

    #[test]
    fn an_interrupted_call_is_made_again_and_a_real_error_is_returned() {
        let mut calls = 0;
        let result = super::retry_interrupted(|| {
            calls += 1;
            match calls {
                1 | 2 => Err(io::Error::from(io::ErrorKind::Interrupted)),
                _ => Ok(calls),
            }
        });
        assert_eq!(result.unwrap(), 3);

        let mut calls = 0;
        let result: io::Result<()> = super::retry_interrupted(|| {
            calls += 1;
            Err(io::Error::from_raw_os_error(libc::ECHILD))
        });
        assert_eq!(result.unwrap_err().raw_os_error(), Some(libc::ECHILD));
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_running_child_is_not_exited_and_an_exited_one_is_seen_without_reaping() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        assert!(!super::child_exited(child.id()).unwrap());
        child.kill().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !super::child_exited(child.id()).unwrap() {
            assert!(std::time::Instant::now() < deadline, "never seen to exit");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // Still unreaped: seen again, and only `wait` reaps it.
        assert!(super::child_exited(child.id()).unwrap());
        child.wait().unwrap();
        assert!(super::child_exited(child.id()).is_err());
    }
}

//! The built-in terminal's session: a real pseudo-terminal running `/bin/sh` (never the
//! user's own shell or startup files) with a clean, explicit environment.
//!
//! Every test that starts a shell records the ids of what it starts in files, and a
//! [`Started`] guard kills whatever is still running when the test ends, also when an
//! assertion fails. Waits poll against generous deadlines: the machine may be busy.
//! The tests run one at a time ([`SERIAL`]) so descriptor counts are this test's own.
//!
//! Unix only: the pseudo-terminal, `/bin/sh`, `ps` and the signals are Unix's.

#![cfg(unix)]

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::TestRepo;
use memegit_core::terminal::{OutputWindow, TermSession};

/// Long enough for a busy machine; every wait polls and returns as soon as it can.
const WITHIN: Duration = Duration::from_secs(10);

/// Held by every test: see the module comment.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A clean environment: nothing of the person's own, no startup file to read.
fn clean_env(home: &Path) -> HashMap<String, String> {
    HashMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), home.display().to_string()),
        ("PS1".to_string(), "$ ".to_string()),
        ("LANG".to_string(), "C".to_string()),
    ])
}

/// What a session printed, and whether its shell exited by itself.
#[derive(Clone, Default)]
struct Seen {
    out: Arc<Mutex<Vec<u8>>>,
}

impl Seen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()).into_owned()
    }

    /// Waits until the output contains `needle`.
    fn wait_for(&self, needle: &str) {
        let deadline = Instant::now() + WITHIN;
        while !self.text().contains(needle) {
            assert!(
                Instant::now() < deadline,
                "never saw {needle:?}; output so far: {:?}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// A session under test with the folder it records process ids in.
struct Started {
    dir: tempfile::TempDir,
    seen: Seen,
    /// Fires when `on_exit` is called.
    exited: mpsc::Receiver<()>,
    /// Disconnects once the reader thread has dropped both callbacks, i.e. ended.
    reader_alive: mpsc::Receiver<()>,
    session: Option<TermSession>,
}

impl Started {
    /// `/bin/sh` in a pseudo-terminal of 80×24, in `cwd`.
    fn sh(cwd: &Path) -> Started {
        let dir = tempfile::tempdir().unwrap();
        let seen = Seen::default();
        let (exit_tx, exited) = mpsc::channel();
        let (alive_tx, reader_alive) = mpsc::channel::<()>();
        let out = seen.out.clone();
        let alive_data = alive_tx.clone();
        let session = TermSession::open_shell(
            Path::new("/bin/sh"),
            &[],
            cwd,
            &clean_env(dir.path()),
            80,
            24,
            move |bytes| {
                let _keep = &alive_data;
                out.lock().unwrap().extend_from_slice(&bytes);
            },
            move || {
                let _keep = alive_tx;
                let _ = exit_tx.send(());
            },
        )
        .expect("open a session");
        Started {
            dir,
            seen,
            exited,
            reader_alive,
            session: Some(session),
        }
    }

    fn session(&self) -> &TermSession {
        self.session.as_ref().expect("the session is open")
    }

    /// Types `line` and a newline into the shell.
    fn type_line(&self, line: &str) {
        self.session()
            .write(format!("{line}\n").as_bytes())
            .expect("write to the session");
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Has the shell write its own process id to `shell.pid`, and returns it.
    fn shell_pid(&self) -> libc::pid_t {
        self.type_line(&format!("echo $$ > '{}'", self.file("shell.pid").display()));
        self.pid("shell.pid")
    }

    /// Starts a background job: a script in this test's folder (so it can be told
    /// apart from any other process) that loops until killed, after `trap`. Returns
    /// its process id.
    fn start_job(&self, trap: &str) -> libc::pid_t {
        self.start_job_running(trap, "sleep 1")
    }

    /// [`Started::start_job`] whose loop runs `body`.
    fn start_job_running(&self, trap: &str, body: &str) -> libc::pid_t {
        let script = self.file("job");
        std::fs::write(
            &script,
            format!("#!/bin/sh\n{trap}\nwhile :; do {body}; done\n"),
        )
        .unwrap();
        assert!(
            Command::new("chmod")
                .arg("+x")
                .arg(&script)
                .status()
                .unwrap()
                .success()
        );
        self.type_line(&format!(
            "'{}' & echo $! > '{}'",
            script.display(),
            self.file("job.pid").display()
        ));
        let job = self.pid("job.pid");
        // The shell runs job control, so the job has a process group of its own: ending
        // the shell's group alone would not reach it.
        let shell = self.pid("shell.pid");
        assert_ne!(
            process_group(job),
            process_group(shell),
            "the job shares the shell's process group"
        );
        job
    }

    /// The process id written to `name`, waiting for it.
    fn pid(&self, name: &str) -> libc::pid_t {
        let deadline = Instant::now() + WITHIN;
        loop {
            let read = std::fs::read_to_string(self.file(name)).ok();
            if let Some(pid) = read.and_then(|s| s.trim().parse().ok()) {
                return pid;
            }
            assert!(Instant::now() < deadline, "{name} was never written");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn recorded(&self, name: &str) -> Option<libc::pid_t> {
        std::fs::read_to_string(self.file(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    /// True while the shell `pid` exists in any state, zombie included: it is this
    /// process's child, so until it is reaped its id cannot belong to anything else.
    fn shell_exists(pid: libc::pid_t) -> bool {
        ps_line(pid).is_some_and(|(_, ppid, _)| ppid == std::process::id() as libc::pid_t)
    }

    /// True while the job `pid` runs: alive, not a zombie, and running the script in
    /// this test's folder (so a reused process id is never mistaken for it).
    fn job_runs(&self, pid: libc::pid_t) -> bool {
        ps_line(pid).is_some_and(|(stat, _, command)| {
            !stat.starts_with('Z') && command.contains(&*self.dir.path().to_string_lossy())
        })
    }

    /// Ends the session the way the app does: by dropping it.
    fn drop_session(&mut self) {
        self.session.take();
    }

    /// Waits until the reader thread has ended (both callbacks dropped).
    fn reader_ended_within(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            match self.reader_alive.recv_timeout(Duration::from_millis(20)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                _ if Instant::now() >= deadline => return false,
                _ => {}
            }
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // The session first: it ends everything it started.
        self.session.take();
        // Then anything a failed assertion left behind.
        if let Some(pid) = self.recorded("job.pid")
            && self.job_runs(pid)
        {
            // SAFETY: a process this test started, checked just above.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        if let Some(pid) = self.recorded("shell.pid")
            && Self::shell_exists(pid)
        {
            // SAFETY: this process's own child, not yet reaped, so the id is still its.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

/// `(stat, ppid, command)` of process `pid`; `None` once no such process exists.
fn ps_line(pid: libc::pid_t) -> Option<(String, libc::pid_t, String)> {
    let out = Command::new("ps")
        .args(["-o", "stat=,ppid=,command=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut parts = line.split_whitespace();
    let stat = parts.next()?.to_string();
    let ppid = parts.next()?.parse().ok()?;
    Some((stat, ppid, parts.collect::<Vec<_>>().join(" ")))
}

/// The process group of `pid`.
fn process_group(pid: libc::pid_t) -> libc::pid_t {
    let deadline = Instant::now() + WITHIN;
    loop {
        let out = Command::new("ps")
            .args(["-o", "pgid=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        if let Ok(group) = String::from_utf8_lossy(&out.stdout).trim().parse() {
            return group;
        }
        assert!(Instant::now() < deadline, "no process group for {pid}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Polls `done` until it holds; false if it still does not after `limit`.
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

/// Aborts the whole test binary if the test holding it is still running after `limit`:
/// a regression that hangs fails in seconds instead of stalling the suite.
struct Watchdog(#[allow(dead_code)] mpsc::Sender<()>);

fn watchdog(limit: Duration, test: &'static str) -> Watchdog {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        if let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(limit) {
            eprintln!("watchdog: {test} still running after {limit:?}; aborting");
            std::process::abort();
        }
    });
    Watchdog(tx)
}

/// How long a test that floods a session may take before its watchdog aborts.
const HANG: Duration = Duration::from_secs(60);

/// How many descriptors this process has open.
fn open_descriptors() -> usize {
    std::fs::read_dir("/dev/fd").unwrap().count()
}

#[test]
fn echo_round_trips_through_the_session() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    started.type_line("echo round-$((40+2))-trip");
    // The typed line is echoed as typed; only the shell can have printed the sum.
    started.seen.wait_for("round-42-trip");
}

#[test]
fn session_starts_in_the_repository_root() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    started.type_line("echo \"cwd=[$(pwd -P)]\"");
    started
        .seen
        .wait_for(&format!("cwd=[{}]", repo.path().display()));
}

#[test]
fn resize_is_seen_by_the_shell() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    started.type_line("echo \"size=[$(stty size)]\"");
    started.seen.wait_for("size=[24 80]");
    started.session().resize(132, 43).expect("resize");
    started.type_line("echo \"size=[$(stty size)]\"");
    started.seen.wait_for("size=[43 132]");
}

#[test]
fn exit_in_the_shell_calls_on_exit() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    let shell = started.shell_pid();
    started.type_line("exit");
    started
        .exited
        .recv_timeout(WITHIN)
        .expect("on_exit was never called");
    assert!(
        started.reader_ended_within(WITHIN),
        "the reader thread outlived the shell"
    );
    // The shell has exited; the session still holds it unreaped until it is ended.
    let mut started = started;
    started.drop_session();
    assert!(
        within(WITHIN, || !Started::shell_exists(shell)),
        "the shell was never reaped"
    );
}

/// After a shell exits by itself, a job it left printing to the terminal keeps
/// running while the tab stays open: its output is still drained past
/// `DISCARD_LIMIT`, so it never stalls on a full terminal.
#[test]
fn a_job_left_by_a_shell_that_exited_keeps_running_while_the_session_is_open() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    started.shell_pid();
    let counter = started.file("count");
    let job = started.start_job_running(
        "i=0",
        &format!(
            "i=$((i+1)); echo $i > '{}'; printf '%0500d\\n' 0",
            counter.display()
        ),
    );
    started.type_line("exit");
    started
        .exited
        .recv_timeout(WITHIN)
        .expect("on_exit was never called");
    // A read can catch the file empty (the job empties it before each write), or holding
    // the job's line of zeros beside the number: once the shell has exited, text the job
    // printed for the terminal can land in the file it writes next. So a reading is the
    // largest number in the file, and zero is no reading.
    let count = || -> u64 {
        std::fs::read_to_string(&counter)
            .ok()
            .and_then(|s| s.lines().filter_map(|l| l.trim().parse().ok()).max())
            .unwrap_or(0)
    };
    std::thread::sleep(memegit_core::terminal::DISCARD_LIMIT + Duration::from_secs(1));
    let mut before = 0;
    assert!(
        within(WITHIN, || {
            before = count();
            before > 0
        }),
        "the job's count was never read"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(started.job_runs(job));
    assert!(
        within(WITHIN, || count() > before),
        "the job stalled at {before}"
    );
}

#[test]
fn dropping_the_session_ends_the_shell_process() {
    let _serial = serial();
    let repo = TestRepo::new();
    let before = open_descriptors();
    let mut started = Started::sh(repo.path());
    let shell = started.shell_pid();
    assert!(Started::shell_exists(shell));
    started.drop_session();
    assert!(
        within(WITHIN, || !Started::shell_exists(shell)),
        "the shell still exists (running or a zombie)"
    );
    assert!(
        started.reader_ended_within(WITHIN),
        "the reader thread outlived the session"
    );
    assert!(
        started.exited.try_recv().is_err(),
        "on_exit is for a shell that exits by itself, not one that is ended"
    );
    assert!(
        within(WITHIN, || open_descriptors() <= before),
        "descriptors left open: {} before, {} after",
        before,
        open_descriptors()
    );
}

#[test]
fn dropping_the_session_ends_the_shell_process_and_its_background_job() {
    let _serial = serial();
    let repo = TestRepo::new();
    let mut started = Started::sh(repo.path());
    let shell = started.shell_pid();
    let job = started.start_job("");
    assert!(started.job_runs(job));
    started.drop_session();
    assert!(
        within(WITHIN, || !Started::shell_exists(shell)
            && !started.job_runs(job)),
        "still running: shell {} job {}",
        Started::shell_exists(shell),
        started.job_runs(job)
    );
    assert!(
        started.reader_ended_within(WITHIN),
        "the reader thread was left"
    );
}

#[test]
fn dropping_the_session_ends_a_shell_and_job_that_ignore_the_hang_up() {
    let _serial = serial();
    let repo = TestRepo::new();
    let mut started = Started::sh(repo.path());
    let shell = started.shell_pid();
    // Both ignore the polite signals; only the kill after the grace period ends them.
    let job = started.start_job("trap '' HUP TERM");
    started.type_line("trap '' HUP TERM; echo trapped-$((1+1))");
    started.seen.wait_for("trapped-2");
    started.drop_session();
    assert!(
        within(WITHIN, || !Started::shell_exists(shell)
            && !started.job_runs(job)),
        "still running: shell {} job {}",
        Started::shell_exists(shell),
        started.job_runs(job)
    );
    assert!(
        started.reader_ended_within(WITHIN),
        "the reader thread was left"
    );
}

#[test]
fn an_ended_session_drops_input_and_resizing_without_an_error() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    let session = started.session();
    session.end();
    assert!(!session.write(b"echo late\n").unwrap(), "input was taken");
    assert!(!session.resize(100, 30).unwrap(), "a resize was taken");
}

#[test]
fn a_flood_reaches_on_data_in_bounded_chunks() {
    let _serial = serial();
    let _watchdog = watchdog(HANG, "a_flood_reaches_on_data_in_bounded_chunks");
    let repo = TestRepo::new();
    let sizes: Arc<Mutex<Vec<usize>>> = Arc::default();
    // The callback records chunk sizes and is slow: the shell must wait for it
    // (back-pressure), never queue without bound.
    let recorded = sizes.clone();
    let dir = tempfile::tempdir().unwrap();
    let slow = TermSession::open_shell(
        Path::new("/bin/sh"),
        &[],
        repo.path(),
        &clean_env(dir.path()),
        80,
        24,
        move |bytes| {
            recorded.lock().unwrap().push(bytes.len());
            std::thread::sleep(Duration::from_millis(1));
        },
        || {},
    )
    .unwrap();
    slow.write(b"yes flood-line | head -n 200000\n").unwrap();
    assert!(
        within(WITHIN, || sizes.lock().unwrap().iter().sum::<usize>()
            > 1_000_000),
        "the flood never arrived"
    );
    drop(slow);
    let max = sizes.lock().unwrap().iter().copied().max().unwrap_or(0);
    assert!(
        max <= memegit_core::terminal::READ_CHUNK,
        "a chunk of {max} bytes"
    );
}

/// Set when this test binary is run again as [`exit_helper`]: the folder to record
/// process ids in.
const HELPER_DIR: &str = "MEMEGIT_TEST_TERMINAL_EXIT_DIR";

/// Set to `flood` for [`exit_helper`] to exit while a session floods a consumer that
/// never returns; otherwise it exits with a shell and a job open.
const HELPER_MODE: &str = "MEMEGIT_TEST_TERMINAL_EXIT_MODE";

/// Not a test: run by [`an_app_exiting_with_a_terminal_open_ends_its_shell_and_job`]
/// in a process of its own, which exits with a session open.
#[test]
#[ignore = "run only by an_app_exiting_with_a_terminal_open_ends_its_shell_and_job"]
fn exit_helper() {
    let Some(dir) = std::env::var_os(HELPER_DIR).map(PathBuf::from) else {
        return;
    };
    if std::env::var(HELPER_MODE).is_ok_and(|m| m == "flood") {
        let (first_tx, first) = mpsc::channel();
        let script = format!(
            "echo $$ > '{}'; exec /usr/bin/yes",
            dir.join("shell.pid").display()
        );
        let session = TermSession::open_shell(
            Path::new("/bin/sh"),
            &["-c", &script],
            &dir,
            &clean_env(&dir),
            80,
            24,
            move |_| {
                // The consumer takes one chunk and never returns.
                let _ = first_tx.send(());
                loop {
                    std::thread::park();
                }
            },
            || {},
        )
        .unwrap();
        first.recv_timeout(WITHIN).unwrap();
        // Leaked on purpose: only the exit hook may end it.
        std::mem::forget(session);
        std::process::exit(0);
    }
    let session = TermSession::open_shell(
        Path::new("/bin/sh"),
        &[],
        &dir,
        &clean_env(&dir),
        80,
        24,
        |_| {},
        || {},
    )
    .unwrap();
    let script = dir.join("job");
    let line = format!(
        "echo $$ > '{}'; '{}' & echo $! > '{}'\n",
        dir.join("shell.pid").display(),
        script.display(),
        dir.join("job.pid").display()
    );
    session.write(line.as_bytes()).unwrap();
    let deadline = Instant::now() + WITHIN;
    while !dir.join("job.pid").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    // Leaked on purpose: only the exit hook may end it.
    std::mem::forget(session);
    std::process::exit(0);
}

#[test]
fn an_app_exiting_with_a_terminal_open_ends_its_shell_and_job() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let dir_path = memegit_core::platform::canonical(dir.path()).unwrap();
    let script = dir_path.join("job");
    std::fs::write(
        &script,
        "#!/bin/sh\ntrap '' HUP TERM\nwhile :; do sleep 1; done\n",
    )
    .unwrap();
    assert!(
        Command::new("chmod")
            .arg("+x")
            .arg(&script)
            .status()
            .unwrap()
            .success()
    );
    let leftovers = Leftovers::in_dir(&dir_path);
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["exit_helper", "--exact", "--ignored"])
        .env(HELPER_DIR, &dir_path)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(
        leftovers.shell().is_some() && leftovers.job().is_some(),
        "the helper never started its job"
    );
    assert!(
        within(WITHIN, || !leftovers.job_runs()),
        "the job outlived the app"
    );
    assert!(
        within(WITHIN, || !leftovers.shell_runs()),
        "the shell outlived the app"
    );
}

/// A bounded guard, not a failing-first test: on macOS a process killed with `SIGKILL`
/// does not wait for its terminal output to drain, so this passes even without the
/// reader's discarding once a session ends. The test that does fail without it is
/// `ending_a_session_whose_consumer_never_returns_completes_and_leaves_nothing`.
#[test]
fn an_app_exiting_while_its_terminal_floods_a_stuck_consumer_quits_at_once() {
    let _serial = serial();
    let _watchdog = watchdog(HANG, "an_app_exiting_while_its_terminal_floods");
    let dir = tempfile::tempdir().unwrap();
    let dir_path = memegit_core::platform::canonical(dir.path()).unwrap();
    let leftovers = Leftovers::in_dir(&dir_path);
    let mut helper = Command::new(std::env::current_exe().unwrap())
        .args(["exit_helper", "--exact", "--ignored"])
        .env(HELPER_DIR, &dir_path)
        .env(HELPER_MODE, "flood")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Starting, flooding, then the exit hook: kill the stand-in, drain its terminal,
    // reap it. Bounded whatever the consumer does.
    let deadline = Instant::now() + WITHIN;
    let status = loop {
        if let Some(status) = helper.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = helper.kill();
            let _ = helper.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let status = status.expect("the app hung on exit with a flooding terminal");
    assert!(status.success());
    assert!(
        leftovers.shell().is_some(),
        "the helper never started its flood"
    );
    assert!(
        within(WITHIN, || !leftovers.shell_runs()),
        "the flooding stand-in outlived the app"
    );
}

/// What [`exit_helper`] started (it records the ids in `dir`), killed on drop if still
/// running: also when the helper or an assertion failed.
struct Leftovers {
    dir: PathBuf,
    marker: String,
}

impl Leftovers {
    fn in_dir(dir: &Path) -> Leftovers {
        Leftovers {
            dir: dir.to_path_buf(),
            marker: dir.to_string_lossy().into_owned(),
        }
    }

    fn read(&self, name: &str) -> Option<libc::pid_t> {
        std::fs::read_to_string(self.dir.join(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    fn shell(&self) -> Option<libc::pid_t> {
        self.read("shell.pid")
    }

    fn job(&self) -> Option<libc::pid_t> {
        self.read("job.pid")
    }

    /// The job runs the script in the test's folder, so a reused id is never taken for it.
    fn job_runs(&self) -> bool {
        self.job().is_some_and(|pid| {
            ps_line(pid).is_some_and(|(stat, _, command)| {
                !stat.starts_with('Z') && command.contains(&self.marker)
            })
        })
    }

    /// The shell was the helper's child: once the helper is gone, a shell still running
    /// is an orphan (adopted by process 1) running `/bin/sh` (or `yes`, which the flood
    /// stand-in becomes).
    fn shell_runs(&self) -> bool {
        self.shell().is_some_and(|pid| {
            ps_line(pid).is_some_and(|(stat, ppid, command)| {
                !stat.starts_with('Z')
                    && ppid == 1
                    && (command.starts_with("/bin/sh") || command.starts_with("/usr/bin/yes"))
            })
        })
    }
}

impl Drop for Leftovers {
    fn drop(&mut self) {
        for (pid, runs) in [
            (self.job(), self.job_runs()),
            (self.shell(), self.shell_runs()),
        ] {
            if let (Some(pid), true) = (pid, runs) {
                // SAFETY: a process this test started, checked just above.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

#[test]
fn a_shell_that_exits_while_its_job_may_keep_printing_calls_on_exit() {
    let _serial = serial();
    let repo = TestRepo::new();
    let mut started = Started::sh(repo.path());
    let shell = started.shell_pid();
    // The job prints without pause, so the reader never waits long enough to time out.
    // On macOS this cannot fail without the check after every read: the kernel revokes
    // the terminal when its session leader exits, so the job's writes fail and output
    // stops anyway. It guards systems that do not revoke.
    let job = started.start_job_running("", "echo job-output");
    started.seen.wait_for("job-output");
    started.type_line("exit");
    started
        .exited
        .recv_timeout(WITHIN)
        .expect("on_exit was never called while the job printed");
    assert!(
        started.job_runs(job),
        "the job ended before the session was ended"
    );
    started.drop_session();
    assert!(
        within(WITHIN, || !Started::shell_exists(shell)
            && !started.job_runs(job)),
        "still running: shell {} job {}",
        Started::shell_exists(shell),
        started.job_runs(job)
    );
}

#[test]
fn a_shell_that_exits_at_once_is_seen_as_exited() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let session = TermSession::open_shell(
        Path::new("/bin/sh"),
        &["-c", "exit 0"],
        dir.path(),
        &clean_env(dir.path()),
        80,
        24,
        |_| {},
        move || {
            let _ = tx.send(());
        },
    )
    .unwrap();
    rx.recv_timeout(WITHIN).expect("on_exit was never called");
    assert!(session.exited());
}

#[test]
fn the_output_window_holds_the_sender_until_acknowledged() {
    let window = Arc::new(OutputWindow::new(100));
    assert!(window.take(60));
    assert!(window.take(40));
    assert_eq!(window.outstanding(), 100);
    let blocked = window.clone();
    let sender = std::thread::spawn(move || blocked.take(30));
    std::thread::sleep(Duration::from_millis(100));
    assert!(!sender.is_finished(), "sent beyond the window");
    window.ack(30);
    assert!(sender.join().unwrap());
    assert_eq!(window.outstanding(), 100);
}

#[test]
fn acknowledgements_are_clamped_to_what_is_outstanding() {
    let window = OutputWindow::new(100);
    assert!(window.take(50));
    window.ack(1_000_000);
    assert_eq!(window.outstanding(), 0);
    window.ack(10);
    assert_eq!(window.outstanding(), 0, "never below zero");
    // An over-large acknowledgement does not open the window beyond its size.
    assert!(window.take(100));
    let window = Arc::new(window);
    let blocked = window.clone();
    let sender = std::thread::spawn(move || blocked.take(1));
    std::thread::sleep(Duration::from_millis(100));
    assert!(!sender.is_finished(), "the window opened beyond its size");
    window.close();
    assert!(!sender.join().unwrap(), "a closed window sends nothing");
}

#[test]
fn a_message_larger_than_the_window_goes_alone() {
    let window = OutputWindow::new(100);
    assert!(window.take(150), "nothing outstanding: it may go");
    window.ack(150);
    assert_eq!(window.outstanding(), 0);
}

#[test]
fn ending_a_session_whose_consumer_never_returns_completes_and_leaves_nothing() {
    let _serial = serial();
    let _watchdog = watchdog(HANG, "ending_a_session_whose_consumer_never_returns");
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("shell.pid");
    let script = format!("echo $$ > '{}'; exec /usr/bin/yes", pid_file.display());
    // The consumer blocks on its first chunk until the test lets it go.
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let held = release.clone();
    let (first_tx, first) = mpsc::channel();
    let (alive_tx, alive) = mpsc::channel::<()>();
    let session = TermSession::open_shell(
        Path::new("/bin/sh"),
        &["-c", &script],
        dir.path(),
        &clean_env(dir.path()),
        80,
        24,
        move |_| {
            let _keep = &alive_tx;
            let _ = first_tx.send(());
            let (lock, cv) = &*held;
            let mut go = lock.lock().unwrap();
            while !*go {
                go = cv.wait(go).unwrap();
            }
        },
        || {},
    )
    .unwrap();
    first
        .recv_timeout(WITHIN)
        .expect("no output reached the consumer");
    let shell = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // Let the reader fill the hand-off queue and wait on it.
    std::thread::sleep(Duration::from_millis(200));
    let ended = Instant::now();
    drop(session);
    let gone = within(Duration::from_secs(5), || !Started::shell_exists(shell));
    let took = ended.elapsed();
    // Let the consumer go, so the delivery thread ends and nothing is left.
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    assert!(gone, "the stand-in still exists {took:?} after the end");
    let threads_ended = within(WITHIN, || {
        matches!(
            alive.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        )
    });
    assert!(threads_ended, "the session's threads were left");
}

/// A session on `/bin/sh -c script` in `dir` whose output and exit are held (its
/// delivery waits at a gate, opened on drop), as when the interface lags behind.
struct Held {
    session: Option<TermSession>,
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
}

impl Held {
    fn open(dir: &Path, script: &str) -> Held {
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let (data_gate, exit_gate) = (gate.clone(), gate.clone());
        let wait = |gate: &Arc<(Mutex<bool>, std::sync::Condvar)>| {
            let (lock, cv) = &**gate;
            let mut open = lock.lock().unwrap();
            while !*open {
                open = cv.wait(open).unwrap();
            }
        };
        let session = TermSession::open_shell(
            Path::new("/bin/sh"),
            &["-c", script],
            dir,
            &clean_env(dir),
            80,
            24,
            move |_| wait(&data_gate),
            move || wait(&exit_gate),
        )
        .unwrap();
        Held {
            session: Some(session),
            gate,
        }
    }

    fn session(&self) -> &TermSession {
        self.session.as_ref().unwrap()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(self.session.take());
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
    }
}

#[test]
fn input_to_a_shell_that_exited_by_itself_is_dropped_without_an_error() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let held = Held::open(dir.path(), "echo bye; exit 0");
    assert!(
        within(WITHIN, || held.session().exited()),
        "the shell never exited"
    );
    // Not ended: its output and exit are still held back.
    assert!(!held.session().write(b"late\n").unwrap(), "input was taken");
    // A regression guard that the call is not an error; it does not show the resize
    // rule: whether a resize after the shell exited fails at all on macOS (and so takes
    // the `Ok(false)` path) is not established.
    assert!(
        held.session().resize(100, 30).is_ok(),
        "a resize after the shell exited is not an error"
    );
}

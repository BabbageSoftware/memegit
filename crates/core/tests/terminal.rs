//! The built-in terminal's session: a real pseudo-terminal running `/bin/sh` (never the
//! user's own shell or startup files) with a clean, explicit environment.
//!
//! Every test that starts a shell records the ids of what it starts in files, and a
//! [`Started`] guard kills whatever is still running when the test ends, also when an
//! assertion fails. Waits poll against generous deadlines: the machine may be busy.
//! The tests run one at a time ([`SERIAL`]) so descriptor counts are this test's own.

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
fn an_ended_session_refuses_input_and_resizing() {
    let _serial = serial();
    let repo = TestRepo::new();
    let started = Started::sh(repo.path());
    let session = started.session();
    session.end();
    assert!(session.write(b"echo late\n").is_err());
    assert!(session.resize(100, 30).is_err());
}

#[test]
fn a_flood_reaches_on_data_in_bounded_chunks() {
    let _serial = serial();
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

/// Not a test: run by [`an_app_exiting_with_a_terminal_open_ends_its_shell_and_job`]
/// in a process of its own, which exits with a session open.
#[test]
#[ignore = "run only by an_app_exiting_with_a_terminal_open_ends_its_shell_and_job"]
fn exit_helper() {
    let Some(dir) = std::env::var_os(HELPER_DIR).map(PathBuf::from) else {
        return;
    };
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
    let dir_path = dir.path().canonicalize().unwrap();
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
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["exit_helper", "--exact", "--ignored"])
        .env(HELPER_DIR, &dir_path)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let read = |name: &str| -> Option<libc::pid_t> {
        std::fs::read_to_string(dir_path.join(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    let leftovers = Leftovers {
        marker: dir_path.to_string_lossy().into_owned(),
        shell: read("shell.pid"),
        job: read("job.pid"),
    };
    assert!(
        leftovers.shell.is_some() && leftovers.job.is_some(),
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

/// What [`exit_helper`] started, killed on drop if still running (a failed assertion).
struct Leftovers {
    marker: String,
    shell: Option<libc::pid_t>,
    job: Option<libc::pid_t>,
}

impl Leftovers {
    /// The job runs the script in the test's folder, so a reused id is never taken for it.
    fn job_runs(&self) -> bool {
        self.job.is_some_and(|pid| {
            ps_line(pid).is_some_and(|(stat, _, command)| {
                !stat.starts_with('Z') && command.contains(&self.marker)
            })
        })
    }

    /// The shell was the helper's child: once the helper is gone, a shell still running
    /// is an orphan (adopted by process 1) running `/bin/sh`.
    fn shell_runs(&self) -> bool {
        self.shell.is_some_and(|pid| {
            ps_line(pid).is_some_and(|(stat, ppid, command)| {
                !stat.starts_with('Z') && ppid == 1 && command.starts_with("/bin/sh")
            })
        })
    }
}

impl Drop for Leftovers {
    fn drop(&mut self) {
        for (pid, runs) in [(self.job, self.job_runs()), (self.shell, self.shell_runs())] {
            if let (Some(pid), true) = (pid, runs) {
                // SAFETY: a process this test started, checked just above.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

#[test]
fn a_shell_that_exits_while_its_job_keeps_printing_calls_on_exit() {
    let _serial = serial();
    let repo = TestRepo::new();
    let mut started = Started::sh(repo.path());
    let shell = started.shell_pid();
    // The job prints without pause, so the reader never waits long enough to time out.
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

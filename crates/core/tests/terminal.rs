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
use memegit_core::terminal::TermSession;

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
        let script = self.file("job");
        std::fs::write(
            &script,
            format!("#!/bin/sh\n{trap}\nwhile :; do sleep 1; done\n"),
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
        self.pid("job.pid")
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
    let (shell, job) = (read("shell.pid"), read("job.pid"));
    let marker = dir_path.to_string_lossy().into_owned();
    let job_runs = |pid: libc::pid_t| {
        ps_line(pid)
            .is_some_and(|(stat, _, command)| !stat.starts_with('Z') && command.contains(&marker))
    };
    let gone = within(WITHIN, || job.is_none_or(|pid| !job_runs(pid)));
    if !gone && let Some(pid) = job {
        // SAFETY: the stand-in job this test started, checked just above.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    assert!(
        shell.is_some() && job.is_some(),
        "the helper never started its job"
    );
    assert!(gone, "the job outlived the app");
    // The shell was the helper's child; once the helper is gone it is reaped by the
    // system, so only its absence from the process table can be checked.
    let shell = shell.unwrap();
    assert!(
        within(WITHIN, || ps_line(shell)
            .is_none_or(|(_, ppid, _)| ppid != 1)),
        "the shell outlived the app"
    );
}

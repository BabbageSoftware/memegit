//! Measurement mode: `memegit --measure <out.json> [--repo <path>] [--scroll] [--stage]
//! [--commits <n>]`.
//!
//! The app records how long launch takes (process creation to the first presented
//! frame), how long until the first graph rows are drawn, the scroll run's frame
//! statistics and, after the scroll run, how long a 2,000-line diff takes to show
//! (first and warm), and with `--stage` how long staging one file takes to show in the
//! staged list, writes them to `<out.json>`, and exits by itself: 0 when every
//! expected mark arrived, 1 on an error or after [`TIMEOUT`] without them.
//!
//! Measurement mode never reads or writes the person's settings. `--commits <n>` sets
//! the graph's commit limit (100 to 100,000) for the run only; without it the default
//! applies. `--repo`, `--scroll`, `--stage` and `--commits` mean nothing without
//! `--measure`. `--stage` changes the repository's
//! index: give it a copy. `--stay-open` keeps the app running
//! after the file is written (and disables the timeout) so `measure-memory.sh` can
//! sample it; that script stops the app itself.
//!
//! This module and its two commands are compiled into every build, behind no Cargo feature or
//! `cfg`; without `--measure`, `measure_mark` does nothing and `measure_config` answers every field
//! false. The file written is one JSON object with `launch_ms`, `first_graph_ms`, `scroll`,
//! `diff_ms`, `diff_warm_ms` and `stage_ms` (each `null` until measured) and, after a failure,
//! `error`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

/// How long the app waits for every expected mark, counted from process creation,
/// before it writes what it has with an `error` and exits non-zero.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// A moment the interface reports.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureMark {
    /// The first frame has been presented.
    FirstFrame,
    /// The first frame that draws real graph rows has been presented.
    FirstGraphRows,
    /// The scripted scroll through the whole graph has finished; carries its stats.
    ScrollDone,
    /// A file's diff was clicked and its editor has been painted; carries the time
    /// between the two in milliseconds, measured by the interface. Sent twice after the
    /// scroll run: the first (which loads the editor's code) and a warm one.
    DiffShown,
    /// The Stage button of an unstaged file was clicked and the staged list showing that
    /// file has been painted; carries the time between the two in milliseconds,
    /// measured by the interface.
    StageShown,
}

/// What the scripted scroll saw.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, PartialEq)]
pub struct ScrollStats {
    /// 60 fps frame slots (1000/60 ms each) the run lasted: total elapsed time over
    /// the slot, rounded, whatever the display's refresh rate.
    pub frames: u32,
    /// Slots missed: for each interval `d` between frames, `round(d / slot) - 1`
    /// (at least 0), summed. A 300 ms stall misses 17 slots, not 1.
    pub over_budget: u32,
    /// Blank rows the graph drew during the run (from its running total).
    pub blank_rows: u32,
    /// 95th percentile frame duration.
    pub p95_ms: f32,
}

/// What the command line asked to measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasureArgs {
    /// `--measure <file>`: where the results are written.
    pub out: PathBuf,
    /// `--repo <path>`: the repository opened for the run; with it the run also waits
    /// for `FirstGraphRows`.
    pub repo: Option<PathBuf>,
    /// `--scroll`: the run waits for `ScrollDone` and both `DiffShown` marks.
    pub scroll: bool,
    /// `--stage`: the run waits for `StageShown`.
    pub stage: bool,
    /// `--stay-open`: the app keeps running after the file is written, with no timeout.
    pub stay_open: bool,
    /// `--commits <n>`: the graph's commit limit for this run only.
    pub commits: Option<u32>,
}

/// Reads the arguments after the program name. `Ok(None)` without `--measure <file>`,
/// in which case every other flag is ignored and the app starts normally. A bare
/// `--measure` with no value is an error, and so is `--commits` without a whole number
/// from 100 to 100,000; `--repo` with no value is ignored. Unknown arguments are ignored.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Option<MeasureArgs>, String> {
    let (mut out, mut repo, mut scroll, mut stage, mut stay_open) =
        (None, None, false, false, false);
    let mut commits: Option<Option<OsString>> = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--measure") => {
                out = Some(PathBuf::from(
                    args.next().ok_or("--measure needs an output file")?,
                ))
            }
            Some("--repo") => repo = args.next().map(PathBuf::from),
            Some("--scroll") => scroll = true,
            Some("--stage") => stage = true,
            Some("--stay-open") => stay_open = true,
            Some("--commits") => commits = Some(args.next()),
            _ => {}
        }
    }
    if out.is_none() {
        return Ok(None);
    }
    let commits = match commits {
        None => None,
        Some(value) => Some(
            value
                .and_then(|v| v.to_str()?.parse::<u32>().ok())
                .filter(|n| crate::settings::GRAPH_COMMIT_LIMITS.contains(n))
                .ok_or("--commits needs a whole number from 100 to 100000")?,
        ),
    };
    Ok(out.map(|out| MeasureArgs {
        out,
        repo,
        scroll,
        stage,
        stay_open,
        commits,
    }))
}

/// What the caller must do after a mark or an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Keep running.
    Continue,
    /// The run is over: exit the app with this code.
    Exit(i32),
}

/// The output file's contents. Every key is always present; `error` only on failure.
#[derive(Serialize, Default, Debug, Clone)]
struct Record {
    /// Process creation to the first presented frame (`FirstFrame`).
    launch_ms: Option<f64>,
    /// Process creation to the first frame with real graph rows (`FirstGraphRows`).
    first_graph_ms: Option<f64>,
    /// The scroll run's statistics (`ScrollDone`).
    scroll: Option<ScrollStats>,
    /// Click on the 2,000-line diff's file to its editor painted, the editor's code
    /// loaded for the first time included.
    diff_ms: Option<f64>,
    /// The same, once more after the editor was closed: its code already loaded.
    diff_warm_ms: Option<f64>,
    /// Click on an unstaged file's Stage button to the staged list showing it painted.
    stage_ms: Option<f64>,
    /// Why the run failed: a mark without its data, the `--repo` repository failing to
    /// open, or the timeout naming the marks still missing. Left out of the file when the
    /// run did not fail.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// One measurement run.
pub struct Measurement {
    /// What the command line asked for.
    args: MeasureArgs,
    /// When the process was created: `launch_ms`, `first_graph_ms` and the timeout count
    /// from it.
    start: SystemTime,
    /// What is recorded so far, and whether the run has ended (after which marks and
    /// failures are ignored).
    state: Mutex<(Record, bool)>,
}

impl Measurement {
    /// `start` is when the process was created.
    pub fn new(args: MeasureArgs, start: SystemTime) -> Self {
        Self {
            args,
            start,
            state: Mutex::new((Record::default(), false)),
        }
    }

    /// What the command line asked for.
    pub fn args(&self) -> &MeasureArgs {
        &self.args
    }

    /// Records `name` at the current time. The first of each mark counts; repeats
    /// and anything after the run ended are ignored, except that `DiffShown` counts
    /// twice: first `diff_ms`, then `diff_warm_ms`. `duration_ms` is needed by
    /// `DiffShown` and `StageShown` only.
    pub fn mark(
        &self,
        name: MeasureMark,
        extra: Option<ScrollStats>,
        duration_ms: Option<f32>,
    ) -> Outcome {
        let ms = elapsed_ms(self.start, SystemTime::now());
        self.update(|r| {
            match name {
                MeasureMark::FirstFrame => {
                    r.launch_ms.get_or_insert(ms);
                }
                MeasureMark::FirstGraphRows => {
                    r.first_graph_ms.get_or_insert(ms);
                }
                MeasureMark::ScrollDone => match extra {
                    Some(stats) => {
                        r.scroll.get_or_insert(stats);
                    }
                    None => r.error = Some("ScrollDone arrived without scroll stats".into()),
                },
                MeasureMark::DiffShown => match duration_ms {
                    Some(d) if r.diff_ms.is_none() => r.diff_ms = Some(f64::from(d)),
                    Some(d) => {
                        r.diff_warm_ms.get_or_insert(f64::from(d));
                    }
                    None => r.error = Some("DiffShown arrived without a duration".into()),
                },
                MeasureMark::StageShown => match duration_ms {
                    Some(d) => {
                        r.stage_ms.get_or_insert(f64::from(d));
                    }
                    None => r.error = Some("StageShown arrived without a duration".into()),
                },
            };
        })
    }

    /// Ends the run with `error`, keeping what was recorded.
    pub fn fail(&self, error: String) -> Outcome {
        self.update(|r| {
            r.error.get_or_insert(error);
        })
    }

    /// Called at the deadline: ends the run with an error naming the missing marks.
    /// Does nothing if the run already ended.
    pub fn timeout(&self) -> Outcome {
        let missing = {
            let state = self.lock();
            if state.1 {
                return Outcome::Continue;
            }
            self.missing(&state.0).join(", ")
        };
        self.fail(format!(
            "timed out after {} s waiting for {missing}",
            TIMEOUT.as_secs()
        ))
    }

    /// The marks this run still needs.
    fn missing(&self, r: &Record) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if r.launch_ms.is_none() {
            missing.push("FirstFrame");
        }
        if self.args.repo.is_some() && r.first_graph_ms.is_none() {
            missing.push("FirstGraphRows");
        }
        if self.args.scroll && r.scroll.is_none() {
            missing.push("ScrollDone");
        }
        if self.args.scroll && (r.diff_ms.is_none() || r.diff_warm_ms.is_none()) {
            missing.push("DiffShown");
        }
        if self.args.stage && r.stage_ms.is_none() {
            missing.push("StageShown");
        }
        missing
    }

    /// Applies `f`, rewrites the file, and says whether the run just ended.
    fn update(&self, f: impl FnOnce(&mut Record)) -> Outcome {
        let mut state = self.lock();
        if state.1 {
            return Outcome::Continue;
        }
        f(&mut state.0);
        let code = if state.0.error.is_some() {
            1
        } else if self.missing(&state.0).is_empty() {
            0
        } else {
            // Written after every mark so a stopped or crashed run still leaves a file.
            let _ = write(&self.args.out, &state.0);
            return Outcome::Continue;
        };
        if let Err(e) = write(&self.args.out, &state.0) {
            eprintln!("memegit: could not write {}: {e}", self.args.out.display());
        }
        state.1 = true;
        if self.args.stay_open {
            Outcome::Continue
        } else {
            Outcome::Exit(code)
        }
    }

    /// The run's state; a lock poisoned by a panic is taken over, not passed on.
    fn lock(&self) -> std::sync::MutexGuard<'_, (Record, bool)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Milliseconds from `start` to `now`; 0 when `now` is earlier.
fn elapsed_ms(start: SystemTime, now: SystemTime) -> f64 {
    now.duration_since(start).unwrap_or_default().as_secs_f64() * 1000.0
}

/// Writes atomically, so a script never reads half a file.
fn write(out: &Path, record: &Record) -> std::io::Result<()> {
    let tmp = out.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, out)
}

/// The run in progress; `None` when the app was not started with `--measure`.
pub struct MeasureState(pub Option<std::sync::Arc<Measurement>>);

/// Records a measurement mark. Does nothing unless the app was started with
/// `--measure`: it never writes a file or exits otherwise.
#[tauri::command]
pub fn measure_mark(
    app: AppHandle,
    state: State<'_, MeasureState>,
    name: MeasureMark,
    extra: Option<ScrollStats>,
    duration_ms: Option<f32>,
) {
    if let Some(m) = &state.0 {
        finish(&app, m.mark(name, extra, duration_ms));
    }
}

/// What measurement mode asks of the interface.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeasureConfig {
    /// The app was started with `--measure`.
    pub active: bool,
    /// `--scroll` was given: scroll the graph by script once it is complete, then
    /// time the 2,000-line diff.
    pub scroll: bool,
    /// `--stage` was given: stage the first unstaged file by script and time it.
    pub stage: bool,
}

impl MeasureState {
    /// What the run asks of the interface; every field false without a run.
    pub fn config(&self) -> MeasureConfig {
        MeasureConfig {
            active: self.0.is_some(),
            scroll: self.0.as_ref().is_some_and(|m| m.args.scroll),
            stage: self.0.as_ref().is_some_and(|m| m.args.stage),
        }
    }
}

/// What measurement mode asks of the interface; `active`, `scroll` and `stage` are each
/// false outside measurement mode.
#[tauri::command]
pub fn measure_config(state: State<'_, MeasureState>) -> MeasureConfig {
    state.config()
}

/// Exits the app if the run is over.
pub fn finish(app: &AppHandle, outcome: Outcome) {
    if let Outcome::Exit(code) = outcome {
        app.exit(code);
    }
}

/// Ends the run at [`TIMEOUT`] after process creation if it has not ended by then.
/// Exits from this thread too if the event loop does not respond, so a hung
/// interface still ends the run.
pub fn start_timeout(app: AppHandle, m: std::sync::Arc<Measurement>) {
    if m.args.stay_open {
        return;
    }
    std::thread::spawn(move || {
        let deadline = m.start + TIMEOUT;
        if let Ok(wait) = deadline.duration_since(SystemTime::now()) {
            std::thread::sleep(wait);
        }
        if let Outcome::Exit(code) = m.timeout() {
            app.exit(code);
            std::thread::sleep(Duration::from_secs(2));
            // A deliberate end, without the exit event when the event loop hangs.
            crate::crash_log::end_session();
            std::process::exit(code);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn measure_file_has_launch_ms_after_first_frame_mark() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("measure.json");
        let start = SystemTime::now() - Duration::from_millis(250);
        let m = Measurement::new(args(&out, None, false), start);
        assert_eq!(
            m.mark(MeasureMark::FirstFrame, None, None),
            Outcome::Exit(0)
        );
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        let launch = json["launch_ms"].as_f64().unwrap();
        assert!((250.0..60_000.0).contains(&launch), "launch_ms {launch}");
        assert!(json["first_graph_ms"].is_null());
        assert!(json["scroll"].is_null());
        assert!(json.get("error").is_none());
    }

    fn read(out: &std::path::Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(out).unwrap()).unwrap()
    }

    #[test]
    fn repo_and_scroll_are_ignored_without_measure() {
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            parse_args(os(&["--repo", "/r", "--scroll", "--stay-open"])),
            Ok(None)
        );
        let parsed = parse_args(os(&[
            "-psn_0_1",
            "--scroll",
            "--measure",
            "/o.json",
            "--repo",
            "/r",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(parsed.out, PathBuf::from("/o.json"));
        assert_eq!(parsed.repo, Some(PathBuf::from("/r")));
        assert!(parsed.scroll && !parsed.stay_open && !parsed.stage);
        let staged = parse_args(os(&["--measure", "/o.json", "--stage"]))
            .unwrap()
            .unwrap();
        assert!(staged.stage && !staged.scroll);
        assert_eq!(parse_args(os(&["--stage"])), Ok(None));
        assert!(parse_args(os(&["--measure"])).is_err());
        assert!(parse_args(os(&["--scroll", "--measure"])).is_err());
    }

    #[test]
    fn a_repo_flag_without_a_value_never_stops_the_app() {
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(parse_args(os(&["--repo"])), Ok(None), "normal launch");
        assert_eq!(parse_args(os(&["--scroll", "--repo"])), Ok(None));
        let parsed = parse_args(os(&["--measure", "/o.json", "--repo"]))
            .unwrap()
            .unwrap();
        assert_eq!(parsed.repo, None);
    }

    #[test]
    fn a_repo_run_waits_for_graph_rows_and_scroll_stats() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let m = Measurement::new(args(&out, Some("/r"), true), SystemTime::now());
        assert_eq!(
            m.mark(MeasureMark::FirstFrame, None, None),
            Outcome::Continue
        );
        assert_eq!(
            m.mark(MeasureMark::FirstGraphRows, None, None),
            Outcome::Continue
        );
        let stats = ScrollStats {
            frames: 1200,
            over_budget: 3,
            blank_rows: 0,
            p95_ms: 9.5,
        };
        assert_eq!(
            m.mark(MeasureMark::ScrollDone, Some(stats), None),
            Outcome::Continue,
            "the diff timings are still to come"
        );
        assert_eq!(
            m.mark(MeasureMark::DiffShown, None, Some(120.0)),
            Outcome::Continue
        );
        assert_eq!(
            m.mark(MeasureMark::DiffShown, None, Some(40.0)),
            Outcome::Exit(0)
        );
        let json = read(&out);
        assert!(json["launch_ms"].as_f64().unwrap() <= json["first_graph_ms"].as_f64().unwrap());
        assert_eq!(json["scroll"]["frames"], 1200);
        assert_eq!(json["scroll"]["p95_ms"], 9.5);
        assert_eq!(json["diff_ms"], 120.0);
        assert_eq!(json["diff_warm_ms"], 40.0);
        assert_eq!(
            m.mark(MeasureMark::FirstFrame, None, None),
            Outcome::Continue,
            "run is over"
        );
    }

    #[test]
    fn timeout_keeps_what_was_recorded_and_fails() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let m = Measurement::new(args(&out, Some("/r"), false), SystemTime::now());
        m.mark(MeasureMark::FirstFrame, None, None);
        assert_eq!(m.timeout(), Outcome::Exit(1));
        let json = read(&out);
        assert!(json["launch_ms"].is_f64());
        assert!(json["first_graph_ms"].is_null());
        assert_eq!(
            json["error"],
            "timed out after 30 s waiting for FirstGraphRows"
        );
        assert_eq!(m.timeout(), Outcome::Continue, "only the first end counts");
    }

    #[test]
    fn diff_shown_without_a_duration_fails() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let m = Measurement::new(args(&out, None, true), SystemTime::now());
        assert_eq!(m.mark(MeasureMark::DiffShown, None, None), Outcome::Exit(1));
        assert_eq!(read(&out)["error"], "DiffShown arrived without a duration");
    }

    #[test]
    fn a_stage_run_waits_for_stage_shown_and_records_stage_ms() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let mut a = args(&out, Some("/r"), false);
        a.stage = true;
        let m = Measurement::new(a, SystemTime::now());
        assert_eq!(
            m.mark(MeasureMark::FirstFrame, None, None),
            Outcome::Continue
        );
        assert_eq!(
            m.mark(MeasureMark::FirstGraphRows, None, None),
            Outcome::Continue,
            "the stage timing is still to come"
        );
        assert_eq!(
            m.mark(MeasureMark::StageShown, None, Some(42.5)),
            Outcome::Exit(0)
        );
        let json = read(&out);
        assert_eq!(json["stage_ms"], 42.5);
        assert!(json["diff_ms"].is_null());
    }

    #[test]
    fn stage_shown_without_a_duration_fails() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let mut a = args(&out, None, false);
        a.stage = true;
        let m = Measurement::new(a, SystemTime::now());
        assert_eq!(
            m.mark(MeasureMark::StageShown, None, None),
            Outcome::Exit(1)
        );
        assert_eq!(read(&out)["error"], "StageShown arrived without a duration");
    }

    #[test]
    fn scroll_done_without_stats_fails() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let m = Measurement::new(args(&out, None, true), SystemTime::now());
        assert_eq!(
            m.mark(MeasureMark::ScrollDone, None, None),
            Outcome::Exit(1)
        );
        assert!(read(&out)["error"].is_string());
    }

    #[test]
    fn stay_open_writes_the_file_but_never_exits() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("m.json");
        let mut a = args(&out, None, false);
        a.stay_open = true;
        let m = Measurement::new(a, SystemTime::now());
        assert_eq!(
            m.mark(MeasureMark::FirstFrame, None, None),
            Outcome::Continue
        );
        assert!(read(&out)["launch_ms"].is_f64());
        assert_eq!(m.fail("boom".into()), Outcome::Continue);
    }

    #[test]
    fn measure_config_tells_the_interface_whether_to_scroll() {
        let none = MeasureState(None).config();
        assert_eq!((none.active, none.scroll), (false, false));
        let out = std::path::Path::new("/o.json");
        let plain = MeasureState(Some(std::sync::Arc::new(Measurement::new(
            args(out, None, false),
            SystemTime::now(),
        ))));
        assert_eq!(
            (plain.config().active, plain.config().scroll),
            (true, false)
        );
        let scroll = MeasureState(Some(std::sync::Arc::new(Measurement::new(
            args(out, Some("/r"), true),
            SystemTime::now(),
        ))));
        assert_eq!(
            (scroll.config().active, scroll.config().scroll),
            (true, true)
        );
        assert!(!scroll.config().stage);
        let mut a = args(out, Some("/r"), false);
        a.stage = true;
        let stage = MeasureState(Some(std::sync::Arc::new(Measurement::new(
            a,
            SystemTime::now(),
        ))));
        assert!(stage.config().stage && !stage.config().scroll);
    }

    fn args(out: &std::path::Path, repo: Option<&str>, scroll: bool) -> MeasureArgs {
        MeasureArgs {
            out: out.to_path_buf(),
            repo: repo.map(Into::into),
            scroll,
            stage: false,
            stay_open: false,
            commits: None,
        }
    }

    #[test]
    fn commits_sets_the_limit_of_the_run_within_its_range() {
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        let limit = |n: &str| parse_args(os(&["--measure", "/o.json", "--commits", n]));
        assert_eq!(limit("100000").unwrap().unwrap().commits, Some(100_000));
        assert_eq!(limit("100").unwrap().unwrap().commits, Some(100));
        let none = parse_args(os(&["--measure", "/o.json"])).unwrap().unwrap();
        assert_eq!(none.commits, None, "the default limit");
        for wrong in ["99", "100001", "lots", "-5", "1e3"] {
            let e = limit(wrong).unwrap_err();
            assert!(e.contains("100 to 100000"), "{wrong}: {e}");
        }
        assert!(parse_args(os(&["--measure", "/o.json", "--commits"])).is_err());
        // Without `--measure` it means nothing, like every other flag.
        assert_eq!(parse_args(os(&["--commits", "lots"])), Ok(None));
    }
}

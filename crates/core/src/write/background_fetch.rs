//! The background fetch of auto fetch: Fetch all (one `git fetch --prune --progress --
//! <name>` per remote, in the order `git remote` lists them, see
//! [`RepoWriter::fetch_all`]) run so that nobody notices it until it has something to say.
//!
//! - It is not a step: it takes the write turn directly, so nothing reaches the timeline
//!   and the receipt of the person's last action stays.
//! - It never asks: every prompt is refused at once ([`Prompts::Refuse`]), so a remote
//!   that needs a password, a passphrase or a host-key answer fails. A fetch the GitHub
//!   sign-in answers (its plan from [`net_plan`] is marked "sign-in") is answered by the
//!   prompt hub alone, silently, and still never raises a dialog or a notice.
//! - It never makes anyone wait: it starts only when no write holds or waits for the
//!   turn, and a write that asks for the turn while it runs stops it
//!   ([`RepoWriter::try_background_turn`]).
//! - It leaves a line in the operation log only when a remote's fetch changed a reference
//!   or failed, marked automatic; the first failure may replace the line of the failure
//!   before it, unless that line was another remote's. Every failure has its line, one that happens before `git fetch` runs
//!   included. One remote failing does not stop the others; the outcome is the first
//!   failure, else a change, else no change.
//! - It never hangs: a remote's fetch that prints nothing for [`SILENCE_LIMIT`] is stopped
//!   and fails, and so is one still running after [`LIMIT`]. A fetch that keeps printing
//!   (Git's progress) is let finish, however long its download takes, up to [`LIMIT`].
//! - It starts few processes: none for a repository whose configuration names no remote,
//!   else `git remote`, and per remote the runner's `core.sshCommand` probe and `git
//!   fetch`.
//!
//! Whether a reference changed is told by reading every reference (name and target)
//! in-process before and after each remote's fetch: one pass over `packed-refs` and the
//! loose reference files, no Git process. Pruned branches and new tags count. One remote's
//! "after" is the next one's "before" (the same repository, read one after the other,
//! within the turn), so N remotes cost N + 1 reads; after a failed fetch the next one
//! reads anew.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::prompt::PromptOperation;
use crate::write::net::{NetRun, NetTarget, net_plan};
use crate::write::remote_ops::{NO_PROGRAM_TRANSPORTS, is_usable_remote, remote_addresses};
use crate::write::runner::{Prompts, epoch_ms};
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Result};

/// How long a background fetch's `git fetch` may print nothing before it is stopped; it then
/// counts as a failure, in Git's last words or, when Git said nothing, `The remote did not
/// answer within 30 seconds.` Git prints its progress at least once a second while it
/// downloads, so only a fetch that is stuck (no answer, a helper waiting on a prompt
/// nobody sees) stays silent this long.
pub const SILENCE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a background fetch's `git fetch` may run at most, printing or not; it then
/// counts as a failure, in Git's last words or `The fetch did not finish within 5
/// minutes.`
pub const LIMIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Why a background fetch's `git fetch` was stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// It printed nothing for [`SILENCE_LIMIT`].
    Silent,
    /// It ran for [`LIMIT`].
    TooLong,
}

/// Whether a fetch started at `started`, which last printed at `heard`, is to be stopped
/// at `now`, and else when to look again (the earlier of its two limits).
fn stop_at(
    started: tokio::time::Instant,
    heard: tokio::time::Instant,
    now: tokio::time::Instant,
) -> std::result::Result<tokio::time::Instant, Stop> {
    let too_long = started + LIMIT;
    let silent = heard.max(started) + SILENCE_LIMIT;
    if now >= too_long {
        Err(Stop::TooLong)
    } else if now >= silent {
        Err(Stop::Silent)
    } else {
        Ok(silent.min(too_long))
    }
}

/// How a background fetch ended.
#[derive(Debug)]
pub enum BackgroundFetch {
    /// A write held or waited for the turn: nothing ran.
    Busy,
    /// The repository has no usable remote: nothing ran.
    NoRemote,
    /// The fetch ran and changed no reference. Nothing was logged.
    Unchanged,
    /// The fetch changed at least one reference; `log_entry` is its operation log line.
    Changed {
        /// The operation log line of a remote's fetch that changed a reference; with
        /// several remotes, the last such one.
        log_entry: u64,
    },
    /// The fetch failed, or was stopped at [`SILENCE_LIMIT`] or [`LIMIT`]; the error is redacted and carries its
    /// operation log line.
    Failed(CoreError),
    /// Stopped: a write asked for the turn, or the caller's token fired. Nothing was
    /// logged.
    Cancelled,
}

/// Every reference by full name, with its target (an object id, or the name a symbolic
/// reference points at).
type RefSnapshot = BTreeMap<Vec<u8>, String>;

impl RepoWriter {
    /// Fetches every remote as Fetch all does, in the background: see the module. `replaces`: the log line of the failure before this one in a streak of
    /// failures, which a failure now replaces. `cancel` stops it (a closed tab).
    pub async fn background_fetch(
        &self,
        replaces: Option<u64>,
        cancel: &CancelToken,
    ) -> BackgroundFetch {
        // A token of its own, so a write asking for the turn stops this fetch only.
        let own = CancelToken::new();
        let Some(turn) = self.try_background_turn(&own) else {
            return BackgroundFetch::Busy;
        };
        // Whose line `replaces` is, when this writer logged it: a failure of another
        // remote leaves it in place.
        let replaced = replaces.and_then(|seq| {
            self.fetch_lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .find(|(line, _)| *line == seq)
                .map(|(_, owner)| owner.clone())
        });
        let mut lines = Vec::new();
        let run = fetch_in(&turn, replaces, replaced, &mut lines);
        let outcome = tokio::select! {
            outcome = run => outcome,
            _ = cancel.cancelled() => {
                own.cancel();
                return BackgroundFetch::Cancelled;
            }
        };
        *self.fetch_lines.lock().unwrap_or_else(|e| e.into_inner()) = lines;
        if own.is_cancelled() || cancel.is_cancelled() {
            return BackgroundFetch::Cancelled;
        }
        outcome
    }
}

/// The body of [`RepoWriter::background_fetch`], within its turn: every remote that may
/// reach Git, one fetch each. Every failure leaves one automatic log line, added to
/// `lines` with its remote; the first that may replaces `replaces`: a failure before any
/// remote's fetch always may, a remote's when `replaced` (whose line `replaces` is, when
/// known) is not another remote's.
async fn fetch_in(
    turn: &WriteTurn<'_>,
    replaces: Option<u64>,
    replaced: Option<Option<String>>,
    lines: &mut Vec<(u64, Option<String>)>,
) -> BackgroundFetch {
    let mut base: Vec<String> = NO_PROGRAM_TRANSPORTS
        .iter()
        .map(|a| a.to_string())
        .collect();
    base.extend(["fetch", "--prune", "--progress"].map(String::from));
    let remotes = match listed_remotes(turn).await {
        Ok(remotes) if remotes.is_empty() => return BackgroundFetch::NoRemote,
        Ok(remotes) => remotes,
        Err(e) if e.kind == ErrorKind::Cancelled => return BackgroundFetch::Cancelled,
        Err(e) => {
            let failed = failed_early(turn, &base, replaces, epoch_ms(), Instant::now(), e);
            if let BackgroundFetch::Failed(e) = &failed
                && let Some(line) = e.log_entry
            {
                lines.push((line, None));
            }
            return failed;
        }
    };
    let mut replaces = replaces;
    let mut failure = None;
    let mut changed = None;
    // The references as the last remote's fetch left them: the next one's "before".
    let mut refs = None;
    for remote in &remotes {
        // Another remote's line is never replaced.
        let mine = match &replaced {
            Some(Some(owner)) => owner == remote,
            _ => true,
        };
        let replacing = replaces.filter(|_| mine);
        let (outcome, after) = fetch_one_in(turn, remote, replacing, refs.take()).await;
        refs = after;
        match &outcome {
            BackgroundFetch::Failed(_) => turn.note_remote_run(None, remote, false, false),
            BackgroundFetch::Changed { .. } | BackgroundFetch::Unchanged => {
                turn.note_remote_run(None, remote, false, true)
            }
            _ => {}
        }
        match outcome {
            BackgroundFetch::Cancelled => return BackgroundFetch::Cancelled,
            // Only the first line that may replaces the line before it.
            BackgroundFetch::Failed(e) => {
                if let Some(line) = e.log_entry {
                    lines.push((line, Some(remote.clone())));
                }
                if mine {
                    replaces = None;
                }
                // One failure for the whole fetch (one step of the streak): the first, or
                // the first sign-in failure, so its notice can offer `Connect…`.
                let first_sign_in = e.kind == ErrorKind::SignInFailed
                    && failure
                        .as_ref()
                        .is_some_and(|f: &CoreError| f.kind != ErrorKind::SignInFailed);
                if failure.is_none() || first_sign_in {
                    failure = Some(e);
                }
            }
            BackgroundFetch::Changed { log_entry } => {
                if mine {
                    replaces = None;
                }
                changed = Some(log_entry);
            }
            _ => {}
        }
    }
    match (failure, changed) {
        (Some(e), _) => BackgroundFetch::Failed(e),
        (None, Some(log_entry)) => BackgroundFetch::Changed { log_entry },
        (None, None) => BackgroundFetch::Unchanged,
    }
}

/// A failure before Git's fetch ran, or Git could not start or was ended by a signal:
/// logged under the fetch it was going to run (`args`), as started at `started_ms` and
/// timed from `clock`, replacing `replaces`. Its words leave the core redacted as the log
/// line is, as a failure of Git's fetch does.
fn failed_early(
    turn: &WriteTurn<'_>,
    args: &[String],
    replaces: Option<u64>,
    started_ms: i64,
    clock: Instant,
    mut e: CoreError,
) -> BackgroundFetch {
    e.message = turn.runner().redact(&e.message);
    e.detail = e.detail.as_deref().map(|d| turn.runner().redact(d));
    let output = match &e.detail {
        Some(detail) => format!("{}\n{detail}", e.message),
        None => e.message.clone(),
    };
    let duration = u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX);
    e.log_entry = Some(turn.runner().log_automatic(
        turn.repo_id(),
        args,
        started_ms,
        duration,
        None,
        &output,
        replaces,
    ));
    BackgroundFetch::Failed(e)
}

/// Fetches remote `remote` (one `git remote` listed and that may reach Git), within the
/// turn: never `Busy` or `NoRemote`. A failure leaves one automatic log line, replacing
/// `replaces`. `before`: every reference as the fetch before this one in the turn left
/// them, read then; `None` reads them now. Returns, with the outcome, every reference as
/// this fetch leaves them when that is known (read after it, or nothing ran), for the next.
async fn fetch_one_in(
    turn: &WriteTurn<'_>,
    remote: &str,
    replaces: Option<u64>,
    before: Option<RefSnapshot>,
) -> (BackgroundFetch, Option<RefSnapshot>) {
    let cancel = turn.cancel().clone();
    let started_ms = epoch_ms();
    let clock = Instant::now();
    let started = tokio::time::Instant::now();
    // When Git last printed a line: a fetch that keeps printing is let run.
    let last_heard = Arc::new(Mutex::new(started));
    let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS
        .iter()
        .map(|a| a.to_string())
        .collect();
    args.extend(["fetch", "--prune", "--progress", "--", remote].map(String::from));
    let log = |args: &[String], exit_code: Option<i32>, output: &str| {
        let duration = u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX);
        turn.runner().log_automatic(
            turn.repo_id(),
            args,
            started_ms,
            duration,
            exit_code,
            output,
            replaces,
        )
    };
    let failed_early =
        |args: &[String], e: CoreError| failed_early(turn, args, replaces, started_ms, clock, e);

    let addresses = match remote_addresses(turn, &[remote.to_string()]) {
        Ok(addresses) => addresses,
        // Nothing ran: the references are as they were.
        Err(e) => return (failed_early(&args, e), before),
    };
    let before = match before.map_or_else(|| snapshot(turn), Ok) {
        Ok(refs) => refs,
        Err(e) => return (failed_early(&args, e), None),
    };

    // Git's last lines, already redacted: the words of a fetch stopped at the limit.
    let heard = Arc::new(Mutex::new(VecDeque::<String>::new()));
    let plan = net_plan(
        turn.runner(),
        Some(turn.repo().workdir()),
        NetRun::Fetch,
        NetTarget::Remote(remote),
    )
    .await;
    let sign_in = plan.sign_in;
    let mut cmd = plan.apply(GitCmd::new(args));
    // What Git runs, as its log line says.
    let args = cmd.args.clone();
    // Refused, never asked; a sign-in mark the plan set is kept and answers silently.
    cmd.prompts = Prompts::Refuse;
    cmd.remote_addresses = addresses;
    cmd.unlogged = true;
    // Every exit code comes back as output, so a failure is logged with its code.
    cmd.ok_codes = (0..=255).collect();
    cmd.on_stderr_line = Some({
        let heard = heard.clone();
        let last_heard = last_heard.clone();
        Box::new(move |line: &str| {
            *last_heard.lock().unwrap_or_else(|e| e.into_inner()) = tokio::time::Instant::now();
            let mut heard = heard.lock().unwrap_or_else(|e| e.into_inner());
            heard.push_back(line.to_string());
            if heard.len() > HEARD_LINES {
                heard.pop_front();
            }
        })
    });
    // A token of the command's own: stopped by the turn's token or by the limit.
    let stop = CancelToken::new();
    let run = turn.run_as(cmd, PromptOperation::Fetch, None, &stop);
    tokio::pin!(run);
    let mut stopped = None;
    let result = loop {
        let heard_at = *last_heard.lock().unwrap_or_else(|e| e.into_inner());
        let wake = match stop_at(started, heard_at, tokio::time::Instant::now()) {
            Ok(wake) => wake,
            Err(why) => {
                stopped = Some(why);
                stop.cancel();
                break (&mut run).await;
            }
        };
        tokio::select! {
            result = &mut run => break result,
            _ = cancel.cancelled() => {
                stop.cancel();
                break (&mut run).await;
            }
            // Looked at again: Git may have printed meanwhile.
            _ = tokio::time::sleep_until(wake) => {}
        }
    };
    if let Some(why) = stopped
        && !cancel.is_cancelled()
    {
        let heard = heard.lock().unwrap_or_else(|e| e.into_inner());
        let (words, _) = stopped_at_limit(why, sign_in, &heard, 0);
        let entry = log(&args, None, &words);
        let (_, err) = stopped_at_limit(why, sign_in, &heard, entry);
        return (BackgroundFetch::Failed(err), None);
    }
    let out = match result {
        Ok(out) => out,
        Err(e) if e.kind == ErrorKind::Cancelled => return (BackgroundFetch::Cancelled, None),
        // Ended by a signal, or Git could not start: redacted and logged as a failure
        // before the fetch ran is, so every failure leaves the core by one route.
        Err(e) => return (failed_early(&args, e), None),
    };
    let output = format!("{}{}", String::from_utf8_lossy(&out.stdout), out.stderr);
    if out.code != 0 {
        // A failed fetch may have changed some references: the next one reads them anew.
        let mut err = turn.failure(&out, &args);
        err.log_entry = Some(log(&args, Some(out.code), &output));
        return (BackgroundFetch::Failed(err), None);
    }
    match snapshot(turn) {
        Ok(after) if after == before => (BackgroundFetch::Unchanged, Some(after)),
        Ok(after) => {
            let log_entry = log(&args, Some(0), &output);
            (BackgroundFetch::Changed { log_entry }, Some(after))
        }
        // Unreadable now: logged as a change, so the window reads the references again.
        Err(_) => {
            let log_entry = log(&args, Some(0), &output);
            (BackgroundFetch::Changed { log_entry }, None)
        }
    }
}

/// How many of Git's last output lines a stopped fetch is told with.
const HEARD_LINES: usize = 20;

/// A fetch stopped for `why`, having heard Git's last lines `heard` (redacted): the words
/// its log line `entry` keeps (Git's lines, else [`timed_out_words`]), and its error. A
/// sign-in run's error is the app's sentence alone, with nothing of Git's; any other
/// carries the logged words as its detail.
fn stopped_at_limit(
    why: Stop,
    sign_in: bool,
    heard: &VecDeque<String>,
    entry: u64,
) -> (String, CoreError) {
    let said = heard
        .iter()
        .map(|l| l.trim_end())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let words = if said.is_empty() {
        timed_out_words(why)
    } else {
        said
    };
    let err = CoreError {
        kind: ErrorKind::GitFailed,
        message: timed_out_words(why),
        detail: (!sign_in).then(|| words.clone()),
        log_entry: Some(entry),
        access: None,
    };
    (words, err)
}

/// Why a fetch stopped for `why` failed, as the app says it.
fn timed_out_words(why: Stop) -> String {
    match why {
        Stop::Silent => format!(
            "The remote did not answer within {} seconds.",
            SILENCE_LIMIT.as_secs()
        ),
        Stop::TooLong => format!(
            "The fetch did not finish within {} minutes.",
            LIMIT.as_secs() / 60
        ),
    }
}

/// The remotes to fetch: the names `git remote` lists (run unlogged) that may reach Git
/// ([`is_usable_remote`]), in its order. Empty with no usable remote; a repository whose
/// configuration names no remote, read in-process, starts no Git process at all.
async fn listed_remotes(turn: &WriteTurn<'_>) -> Result<Vec<String>> {
    let gix = turn.repo().gix_for_read()?;
    if gix.remote_names().is_empty() {
        return Ok(Vec::new());
    }
    // A remote's name reaches Git only when Git itself lists it.
    let mut cmd = GitCmd::new(["remote"]);
    cmd.prompts = Prompts::Refuse;
    cmd.unlogged = true;
    let out = turn.run(cmd).await?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty() && is_usable_remote(l))
        .map(str::to_string)
        .collect())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many reference snapshots this thread took: what [`snapshots_taken`] reads.
    static SNAPSHOTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread has read every reference for a background fetch: for tests
/// of how many reads a fetch costs (a single-threaded runtime polls it on one thread).
#[doc(hidden)]
#[cfg(any(test, feature = "test-support"))]
pub fn snapshots_taken() -> usize {
    SNAPSHOTS.with(std::cell::Cell::get)
}

/// Every reference of the repository now, read in-process.
fn snapshot(turn: &WriteTurn<'_>) -> Result<RefSnapshot> {
    #[cfg(any(test, feature = "test-support"))]
    SNAPSHOTS.with(|n| n.set(n.get() + 1));
    let unreadable = |e: &dyn std::fmt::Display| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read the references.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    };
    let gix = turn.repo().gix_for_read()?;
    let platform = gix.references().map_err(|e| unreadable(&e))?;
    let all = platform.all().map_err(|e| unreadable(&e))?;
    let mut refs = RefSnapshot::new();
    // A reference that cannot be read is left out, before and after alike.
    for reference in all.flatten() {
        let target = match reference.target() {
            gix::refs::TargetRef::Object(id) => id.to_string(),
            gix::refs::TargetRef::Symbolic(name) => format!("ref: {}", name.as_bstr()),
        };
        refs.insert(reference.name().as_bstr().to_vec(), target);
    }
    Ok(refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in fetch stopped at the limit leaves the core with the app's sentence
    /// alone; Git's last lines stay in the log line only. Any other fetch keeps them as its
    /// detail, as before.
    #[test]
    fn a_sign_in_fetch_stopped_at_the_limit_carries_none_of_gits_lines() {
        let heard: VecDeque<String> = ["remote: Counting objects", "fatal: x"]
            .map(String::from)
            .into();
        let (logged, err) = stopped_at_limit(Stop::Silent, true, &heard, 7);
        assert_eq!(logged, "remote: Counting objects\nfatal: x");
        assert_eq!(err.message, timed_out_words(Stop::Silent));
        assert_eq!(err.detail, None);
        assert_eq!(err.log_entry, Some(7));
        let (_, err) = stopped_at_limit(Stop::Silent, false, &heard, 7);
        assert_eq!(
            err.detail.as_deref(),
            Some("remote: Counting objects\nfatal: x")
        );
        let (logged, err) = stopped_at_limit(Stop::Silent, false, &VecDeque::new(), 7);
        assert_eq!(logged, timed_out_words(Stop::Silent));
        assert_eq!(err.detail, Some(timed_out_words(Stop::Silent)));
    }

    /// The two stops say why, in the app's words.
    #[test]
    fn each_stop_has_its_sentence() {
        assert_eq!(
            timed_out_words(Stop::Silent),
            "The remote did not answer within 30 seconds."
        );
        assert_eq!(
            timed_out_words(Stop::TooLong),
            "The fetch did not finish within 5 minutes."
        );
        let (_, err) = stopped_at_limit(Stop::TooLong, true, &VecDeque::new(), 1);
        assert_eq!(err.message, "The fetch did not finish within 5 minutes.");
    }

    /// A fetch that keeps printing is let run past the silence limit, up to the overall
    /// limit; one that goes quiet is stopped once it has been quiet for the silence limit.
    #[test]
    fn a_fetch_is_stopped_by_silence_or_by_the_overall_limit() {
        let start = tokio::time::Instant::now();
        let secs = std::time::Duration::from_secs;
        // Nothing heard yet: looked at again when the silence limit is reached.
        assert_eq!(stop_at(start, start, start), Ok(start + SILENCE_LIMIT));
        assert_eq!(
            stop_at(start, start, start + secs(29)),
            Ok(start + SILENCE_LIMIT)
        );
        assert_eq!(stop_at(start, start, start + secs(30)), Err(Stop::Silent));
        // Heard at 25 s: still running at 50 s, stopped at 55 s.
        let heard = start + secs(25);
        assert_eq!(
            stop_at(start, heard, start + secs(50)),
            Ok(heard + SILENCE_LIMIT)
        );
        assert_eq!(stop_at(start, heard, start + secs(55)), Err(Stop::Silent));
        // Printing all along: stopped at the overall limit, and woken for it.
        let heard = start + LIMIT - secs(1);
        assert_eq!(
            stop_at(start, heard, start + LIMIT - secs(1)),
            Ok(start + LIMIT)
        );
        assert_eq!(stop_at(start, heard, start + LIMIT), Err(Stop::TooLong));
    }
}

//! The background fetch of auto fetch: the toolbar's Fetch (`git fetch --prune --progress
//! -- <active>`, see [`RepoWriter::fetch`]) run so that nobody notices it until it has
//! something to say.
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
//! - It leaves a line in the operation log only when it changed a reference or failed,
//!   marked automatic; a failure may replace the line of the failure before it. Every
//!   failure has its line, one that happens before `git fetch` runs included.
//! - It never runs for long: a fetch still running after [`LIMIT`] is stopped and fails.
//! - It starts few processes: none for a repository whose configuration names no remote,
//!   else `git remote`, the runner's `core.sshCommand` probe and `git fetch`.
//!
//! Whether a reference changed is told by reading every reference (name and target)
//! in-process before and after the fetch: one pass over `packed-refs` and the loose
//! reference files, no Git process. Pruned branches and new tags count.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::prompt::PromptOperation;
use crate::write::net::{NetRun, NetTarget, net_plan};
use crate::write::remote_ops::{NO_PROGRAM_TRANSPORTS, remote_addresses};
use crate::write::runner::{Prompts, epoch_ms};
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Result};

/// How long a background fetch's `git fetch` may run before it is stopped; it then counts
/// as a failure, in Git's last words or, when Git said nothing, `The remote did not
/// answer within 30 seconds.`
pub const LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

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
    Changed { log_entry: u64 },
    /// The fetch failed, or ran past [`LIMIT`]; the error is redacted and carries its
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
    /// Fetches the active remote as the toolbar's Fetch does, in the background: see the
    /// module. `replaces`: the log line of the failure before this one in a streak of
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
        let run = fetch_in(&turn, replaces);
        let outcome = tokio::select! {
            outcome = run => outcome,
            _ = cancel.cancelled() => {
                own.cancel();
                return BackgroundFetch::Cancelled;
            }
        };
        if own.is_cancelled() || cancel.is_cancelled() {
            return BackgroundFetch::Cancelled;
        }
        outcome
    }
}

/// The body of [`RepoWriter::background_fetch`], within its turn. Every failure leaves
/// one automatic log line, replacing `replaces`.
async fn fetch_in(turn: &WriteTurn<'_>, replaces: Option<u64>) -> BackgroundFetch {
    let cancel = turn.cancel().clone();
    let started_ms = epoch_ms();
    let clock = Instant::now();
    let deadline = tokio::time::Instant::now() + LIMIT;
    let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS
        .iter()
        .map(|a| a.to_string())
        .collect();
    args.extend(["fetch", "--prune", "--progress"].map(String::from));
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
    // Failed before Git's fetch ran, or Git could not start or was ended by a signal:
    // logged under the fetch it was going to run. Its words leave the core redacted as the
    // log line is, as a failure of Git's fetch does.
    let failed_early = |args: &[String], mut e: CoreError| {
        e.message = turn.runner().redact(&e.message);
        e.detail = e.detail.as_deref().map(|d| turn.runner().redact(d));
        let output = match &e.detail {
            Some(detail) => format!("{}\n{detail}", e.message),
            None => e.message.clone(),
        };
        e.log_entry = Some(log(args, None, &output));
        BackgroundFetch::Failed(e)
    };

    let active = match active_remote(turn).await {
        Ok(Some(active)) => active,
        Ok(None) => return BackgroundFetch::NoRemote,
        Err(e) if e.kind == ErrorKind::Cancelled => return BackgroundFetch::Cancelled,
        Err(e) => return failed_early(&args, e),
    };
    args.extend(["--".to_string(), active.clone()]);
    let addresses = match remote_addresses(turn, std::slice::from_ref(&active)) {
        Ok(addresses) => addresses,
        Err(e) => return failed_early(&args, e),
    };
    let before = match snapshot(turn) {
        Ok(refs) => refs,
        Err(e) => return failed_early(&args, e),
    };

    // Git's last lines, already redacted: the words of a fetch stopped at the limit.
    let heard = Arc::new(Mutex::new(VecDeque::<String>::new()));
    let mut cmd = net_plan(
        turn.runner(),
        Some(turn.repo().workdir()),
        NetRun::Fetch,
        NetTarget::Remote(&active),
    )
    .await
    .apply(GitCmd::new(args));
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
        Box::new(move |line: &str| {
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
    let mut timed_out = false;
    let result = tokio::select! {
        result = &mut run => result,
        _ = cancel.cancelled() => {
            stop.cancel();
            (&mut run).await
        }
        _ = tokio::time::sleep_until(deadline) => {
            timed_out = true;
            stop.cancel();
            (&mut run).await
        }
    };
    if timed_out && !cancel.is_cancelled() {
        let heard = heard.lock().unwrap_or_else(|e| e.into_inner());
        let said = heard
            .iter()
            .map(|l| l.trim_end())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let words = if said.is_empty() {
            timed_out_words()
        } else {
            said
        };
        let entry = log(&args, None, &words);
        return BackgroundFetch::Failed(CoreError {
            kind: ErrorKind::GitFailed,
            message: timed_out_words(),
            detail: Some(words),
            log_entry: Some(entry),
        });
    }
    let out = match result {
        Ok(out) => out,
        Err(e) if e.kind == ErrorKind::Cancelled => return BackgroundFetch::Cancelled,
        // Ended by a signal, or Git could not start: redacted and logged as a failure
        // before the fetch ran is, so every failure leaves the core by one route.
        Err(e) => return failed_early(&args, e),
    };
    let output = format!("{}{}", String::from_utf8_lossy(&out.stdout), out.stderr);
    if out.code != 0 {
        let mut err = turn.failure(&out, &args);
        err.log_entry = Some(log(&args, Some(out.code), &output));
        return BackgroundFetch::Failed(err);
    }
    match snapshot(turn) {
        Ok(after) if after == before => BackgroundFetch::Unchanged,
        // Unreadable now: logged as a change, so the window reads the references again.
        _ => BackgroundFetch::Changed {
            log_entry: log(&args, Some(0), &output),
        },
    }
}

/// How many of Git's last output lines a fetch stopped at [`LIMIT`] is told with.
const HEARD_LINES: usize = 20;

/// Why a fetch stopped at [`LIMIT`] failed, when Git printed nothing.
fn timed_out_words() -> String {
    format!(
        "The remote did not answer within {} seconds.",
        LIMIT.as_secs()
    )
}

/// The active remote, chosen as the toolbar's Fetch chooses it: among the names `git
/// remote` lists (run unlogged), by the in-process resolver. `None` with no usable remote;
/// a repository whose configuration names no remote, read in-process, starts no Git
/// process at all.
async fn active_remote(turn: &WriteTurn<'_>) -> Result<Option<String>> {
    let gix = turn.repo().gix_for_read()?;
    if gix.remote_names().is_empty() {
        return Ok(None);
    }
    // A remote's name reaches Git only when Git itself lists it.
    let mut cmd = GitCmd::new(["remote"]);
    cmd.prompts = Prompts::Refuse;
    cmd.unlogged = true;
    let out = turn.run(cmd).await?;
    let remotes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    if remotes.is_empty() {
        return Ok(None);
    }
    Ok(crate::read::refs::active_remote(&gix, &remotes))
}

/// Every reference of the repository now, read in-process.
fn snapshot(turn: &WriteTurn<'_>) -> Result<RefSnapshot> {
    let unreadable = |e: &dyn std::fmt::Display| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read the references.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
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

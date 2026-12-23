//! The background fetch of auto fetch: the toolbar's Fetch (`git fetch --prune --progress
//! -- <active>`, see [`RepoWriter::fetch`]) run so that nobody notices it until it has
//! something to say.
//!
//! - It is not a step: it takes the write turn directly, so nothing reaches the timeline
//!   and the receipt of the person's last action stays.
//! - It never asks: every prompt is refused at once ([`Prompts::Refuse`]), so a remote
//!   that needs a password, a passphrase or a host-key answer fails.
//! - It never makes anyone wait: it starts only when no write holds or waits for the
//!   turn, and a write that asks for the turn while it runs stops it
//!   ([`RepoWriter::try_background_turn`]).
//! - It leaves a line in the operation log only when it changed a reference or failed,
//!   marked automatic; a failure may replace the line of the failure before it.
//!
//! Whether a reference changed is told by reading every reference (name and target)
//! in-process before and after the fetch: one pass over `packed-refs` and the loose
//! reference files, no Git process. Pruned branches and new tags count.

use std::collections::BTreeMap;
use std::time::Instant;

use crate::prompt::PromptOperation;
use crate::write::remote_ops::NO_PROGRAM_TRANSPORTS;
use crate::write::runner::{Prompts, epoch_ms};
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Result};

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
    /// The fetch failed; the error is redacted and carries its operation log line.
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

/// The body of [`RepoWriter::background_fetch`], within its turn.
async fn fetch_in(turn: &WriteTurn<'_>, replaces: Option<u64>) -> BackgroundFetch {
    let cancel = turn.cancel().clone();
    let active = match active_remote(turn).await {
        Ok(Some(active)) => active,
        Ok(None) => return BackgroundFetch::NoRemote,
        Err(e) if e.kind == ErrorKind::Cancelled => return BackgroundFetch::Cancelled,
        Err(e) => return BackgroundFetch::Failed(e),
    };
    let ssh_configured = match turn.repo().gix_for_read() {
        Ok(gix) => gix.config_snapshot().string("core.sshCommand").is_some(),
        Err(e) => return BackgroundFetch::Failed(e),
    };
    let before = match snapshot(turn) {
        Ok(refs) => refs,
        Err(e) => return BackgroundFetch::Failed(e),
    };

    let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS
        .iter()
        .map(|a| a.to_string())
        .collect();
    args.extend(["fetch", "--prune", "--progress", "--", active.as_str()].map(String::from));
    let mut cmd = GitCmd::new(args.clone());
    cmd.prompts = Prompts::Refuse { ssh_configured };
    cmd.unlogged = true;
    // Every exit code comes back as output, so a failure is logged with its code.
    cmd.ok_codes = (0..=255).collect();
    let started_ms = epoch_ms();
    let clock = Instant::now();
    let result = turn
        .run_as(cmd, PromptOperation::Fetch, None, &cancel)
        .await;
    let duration = u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX);
    let log = |exit_code: Option<i32>, output: &str| {
        turn.runner().log_automatic(
            turn.repo_id(),
            &args,
            started_ms,
            duration,
            exit_code,
            output,
            replaces,
        )
    };
    let out = match result {
        Ok(out) => out,
        Err(e) if e.kind == ErrorKind::Cancelled => return BackgroundFetch::Cancelled,
        // Ended by a signal, or Git could not start.
        Err(mut e) => {
            let output = e.detail.clone().unwrap_or_else(|| e.message.clone());
            e.log_entry = Some(log(None, &output));
            return BackgroundFetch::Failed(e);
        }
    };
    let output = format!("{}{}", String::from_utf8_lossy(&out.stdout), out.stderr);
    if out.code != 0 {
        let mut err = turn.failure(&out, &args);
        err.log_entry = Some(log(Some(out.code), &output));
        return BackgroundFetch::Failed(err);
    }
    match snapshot(turn) {
        Ok(after) if after == before => BackgroundFetch::Unchanged,
        // Unreadable now: logged as a change, so the window reads the references again.
        _ => BackgroundFetch::Changed {
            log_entry: log(Some(0), &output),
        },
    }
}

/// The active remote, chosen as the toolbar's Fetch chooses it: among the names `git
/// remote` lists (run unlogged), by the in-process resolver. `None` with no usable remote.
async fn active_remote(turn: &WriteTurn<'_>) -> Result<Option<String>> {
    let mut cmd = GitCmd::new(["remote"]);
    cmd.prompts = Prompts::Refuse {
        ssh_configured: true,
    };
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
    let gix = turn.repo().gix_for_read()?;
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

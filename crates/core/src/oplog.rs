//! The operation log: every Git command memegit ran, what it printed, and how it
//! ended. Shown to the person and possibly pasted into bug reports, so nothing a
//! secret could hide in is stored unredacted.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};

/// How many entries the log keeps; older ones are dropped.
pub const MAX_ENTRIES: usize = 500;

/// The most output kept per entry, in bytes: the first [`HEAD_BYTES`] and the rest
/// from the end, where Git puts its verdict.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const HEAD_BYTES: usize = 16 * 1024;

/// What replaces a registered secret.
const REDACTED: &str = "[redacted]";

/// Every secret registered with any log of this process, for [`redact_anywhere`]: a
/// read that runs Git without a log at hand (the status read) redacts with it.
static KNOWN_SECRETS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// `text` with every secret registered with any log of this process and URL credentials
/// removed, as [`OpLog::redact`] removes them: for Git's output shown by a read that has no
/// log at hand.
pub fn redact_anywhere(text: &str) -> String {
    scrub(
        text,
        &KNOWN_SECRETS.read().unwrap_or_else(|e| e.into_inner()),
    )
}

/// One command in the log.
#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
pub struct OpLogEntry {
    /// Increases by one per entry, from 1. A plain TypeScript `number`: never near 2^53.
    #[specta(type = u32)]
    pub seq: u64,
    /// The command as a person would type it, redacted.
    pub command: String,
    /// Milliseconds since the Unix epoch. A plain TypeScript `number`: never near 2^53.
    #[specta(type = i32)]
    pub started_ms: i64,
    pub duration_ms: u32,
    /// `None` when the command did not run to an exit (not started, cancelled, killed).
    pub exit_code: Option<i32>,
    /// Standard output then standard error, redacted and capped.
    pub output: String,
    /// The tab id of the repository the command ran in; `None` for a command that ran in
    /// none (a clone, the login-shell lookup).
    pub repo: Option<u32>,
    /// The number of the step it belongs to in that repository's timeline; `None` for a
    /// command outside every step (a helper read that takes a write turn).
    pub step: Option<u32>,
    /// True for the step's main command: its first command that matches one of the
    /// kind's preview templates (for an undo, its first action).
    pub main: bool,
    /// True for a background fetch (auto fetch), which the log keeps only when it changed
    /// something or failed; absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    /// The `seq` of the entry this one replaced: a background fetch that failed again
    /// replaces its streak's line, which the log then no longer keeps. A plain
    /// TypeScript `number`: never near 2^53.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(type = Option<u32>)]
    pub replaces: Option<u64>,
}

/// Where an entry belongs: see [`OpLogEntry::repo`], [`OpLogEntry::step`] and
/// [`OpLogEntry::main`].
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntryTag {
    pub repo: Option<u32>,
    pub step: Option<u32>,
    pub main: bool,
}

/// The log of the commands memegit ran, newest last.
pub struct OpLog {
    entries: Mutex<VecDeque<OpLogEntry>>,
    secrets: RwLock<Vec<String>>,
    next_seq: AtomicU64,
    on_add: Box<dyn Fn(&OpLogEntry) + Send + Sync>,
}

impl OpLog {
    /// An empty log; `on_add` is called with each entry as it is added.
    pub fn new(on_add: impl Fn(&OpLogEntry) + Send + Sync + 'static) -> OpLog {
        OpLog {
            entries: Mutex::new(VecDeque::new()),
            secrets: RwLock::new(Vec::new()),
            next_seq: AtomicU64::new(1),
            on_add: Box::new(on_add),
        }
    }

    /// The kept entries, oldest first.
    pub fn list(&self) -> Vec<OpLogEntry> {
        self.entries().iter().cloned().collect()
    }

    /// Never shows `secret` again: removes it from entries already kept and from
    /// every later one. An empty string is ignored.
    pub fn add_redaction(&self, secret: String) {
        if secret.is_empty() {
            return;
        }
        let mut secrets = self.secrets.write().unwrap_or_else(|e| e.into_inner());
        if secrets.contains(&secret) {
            return;
        }
        {
            let mut known = KNOWN_SECRETS.write().unwrap_or_else(|e| e.into_inner());
            if !known.contains(&secret) {
                known.push(secret.clone());
            }
        }
        secrets.push(secret);
        for entry in self.entries().iter_mut() {
            entry.command = scrub(&entry.command, &secrets);
            entry.output = scrub(&entry.output, &secrets);
        }
    }

    /// `text` with registered secrets and URL credentials removed, for anything
    /// shown outside the log too (error details).
    pub fn redact(&self, text: &str) -> String {
        scrub(
            text,
            &self.secrets.read().unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// Adds an entry, redacting `command` and `output` and capping `output`. Returns
    /// the entry's `seq`.
    pub(crate) fn record(
        &self,
        command: &str,
        started_ms: i64,
        duration_ms: u32,
        exit_code: Option<i32>,
        output: &str,
        tag: EntryTag,
    ) -> u64 {
        let entry = OpLogEntry {
            seq: self.next_seq.fetch_add(1, Ordering::Relaxed),
            command: self.redact(command),
            started_ms,
            duration_ms,
            exit_code,
            output: cap(self.redact(output)),
            repo: tag.repo,
            step: tag.step,
            main: tag.main,
            automatic: false,
            replaces: None,
        };
        self.push(entry)
    }

    /// Adds the entry of an action of repository `repo` that is not a Git command and not
    /// a step of its timeline (creating a pull request), as [`OpLog::record`] adds one:
    /// redacted, its output capped, `step` `None`. Returns the entry's `seq`.
    pub fn record_action(
        &self,
        repo: u32,
        command: &str,
        started_ms: i64,
        duration_ms: u32,
        exit_code: Option<i32>,
        output: &str,
    ) -> u64 {
        let tag = EntryTag {
            repo: Some(repo),
            step: None,
            main: false,
        };
        self.record(command, started_ms, duration_ms, exit_code, output, tag)
    }

    /// Adds the entry of a background fetch of repository `repo`, marked automatic, as
    /// [`OpLog::record`] adds one; `replaces`: the `seq` of the entry it replaces, which
    /// is removed if still kept. Returns the entry's `seq`.
    // The fields of `record` plus the repository and the replaced entry.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_automatic(
        &self,
        command: &str,
        started_ms: i64,
        duration_ms: u32,
        exit_code: Option<i32>,
        output: &str,
        repo: u32,
        replaces: Option<u64>,
    ) -> u64 {
        let entry = OpLogEntry {
            seq: self.next_seq.fetch_add(1, Ordering::Relaxed),
            command: self.redact(command),
            started_ms,
            duration_ms,
            exit_code,
            output: cap(self.redact(output)),
            repo: Some(repo),
            step: None,
            main: false,
            automatic: true,
            replaces,
        };
        if let Some(old) = replaces {
            self.entries().retain(|e| e.seq != old);
        }
        self.push(entry)
    }

    /// Keeps `entry`, dropping the oldest past [`MAX_ENTRIES`], and tells the listener.
    fn push(&self, entry: OpLogEntry) -> u64 {
        {
            let mut entries = self.entries();
            entries.push_back(entry.clone());
            while entries.len() > MAX_ENTRIES {
                entries.pop_front();
            }
        }
        // Outside the lock, so the listener may read the log.
        (self.on_add)(&entry);
        entry.seq
    }

    fn entries(&self) -> MutexGuard<'_, VecDeque<OpLogEntry>> {
        // Entries are replaced whole, so one left by a panic is still consistent.
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Removes the user-info part, the query and the fragment of every URL
/// (`https://user:token@host/x?private_token=t#f` becomes `https://host/x`), then each
/// secret. In that order, so no registered string can break an address apart before its
/// credentials are found: a secret inside an address goes with them, a bare one is still
/// replaced.
fn scrub(text: &str, secrets: &[String]) -> String {
    let mut out = strip_url_credentials(text);
    for secret in secrets {
        out = out.replace(secret.as_str(), REDACTED);
    }
    out
}

fn strip_url_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let authority_start = at + 3;
        out.push_str(&rest[..authority_start]);
        rest = &rest[authority_start..];
        let authority_len = rest
            .find(|c: char| {
                matches!(c, '/' | '?' | '#' | '"' | '\'' | '<' | '>') || c.is_whitespace()
            })
            .unwrap_or(rest.len());
        if let Some(user_end) = rest[..authority_len].rfind('@') {
            rest = &rest[user_end + 1..];
        }
        // The query and fragment, which can hold a token, go to the end of the URL.
        let url_len = rest
            .find(|c: char| matches!(c, '"' | '\'' | '<' | '>') || c.is_whitespace())
            .unwrap_or(rest.len());
        if let Some(query) = rest[..url_len].find(['?', '#']) {
            out.push_str(&rest[..query]);
            rest = &rest[url_len..];
        }
    }
    out.push_str(rest);
    out
}

/// Keeps at most [`MAX_OUTPUT_BYTES`]: the start and the end, with a note between.
fn cap(text: String) -> String {
    if text.len() <= MAX_OUTPUT_BYTES {
        return text;
    }
    let head_end = floor_char_boundary(&text, HEAD_BYTES);
    let tail_start = ceil_char_boundary(&text, text.len() - (MAX_OUTPUT_BYTES - HEAD_BYTES));
    format!(
        "{}\n[… {} bytes omitted …]\n{}",
        &text[..head_end],
        tail_start - head_end,
        &text[tail_start..]
    )
}

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_char_boundary(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    fn log() -> OpLog {
        OpLog::new(|_| {})
    }

    #[test]
    fn keeps_the_last_500_entries() {
        let log = log();
        for i in 0..600 {
            log.record(&format!("git c{i}"), 0, 0, Some(0), "", EntryTag::default());
        }
        let entries = log.list();
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries[0].command, "git c100");
        assert_eq!(entries[0].seq, 101);
        assert_eq!(entries.last().unwrap().seq, 600);
    }

    #[test]
    fn caps_output_keeping_start_and_end() {
        let log = log();
        let output = format!("START{}é{}END", "a".repeat(40_000), "b".repeat(40_000));
        log.record("git x", 0, 0, Some(0), &output, EntryTag::default());
        let kept = &log.list()[0].output;
        assert!(kept.len() <= MAX_OUTPUT_BYTES + 64);
        assert!(kept.starts_with("START"));
        assert!(kept.ends_with("END"));
        assert!(kept.contains("bytes omitted"));
    }

    #[test]
    fn strips_credentials_from_urls() {
        let cases = [
            ("https://u:tok@github.com/a.git", "https://github.com/a.git"),
            (
                "fetch from http://tok@host:8080 done",
                "fetch from http://host:8080 done",
            ),
            (
                "'ssh://git@host/x' and https://h/p@q",
                "'ssh://host/x' and https://h/p@q",
            ),
            ("git@github.com:o/r.git", "git@github.com:o/r.git"),
            ("no url here", "no url here"),
            (
                "fatal: repository 'https://host/app.git?private_token=s3cret' not found",
                "fatal: repository 'https://host/app.git' not found",
            ),
            (
                "From https://u:p@host/x.git#frag\n * branch main",
                "From https://host/x.git\n * branch main",
            ),
            ("https://host?t=s3cret and more", "https://host and more"),
            ("ssh://git@host/x?a=1#b x", "ssh://host/x x"),
            ("https://h/a https://h/b?t=1", "https://h/a https://h/b"),
        ];
        for (input, expected) in cases {
            assert_eq!(strip_url_credentials(input), expected, "{input}");
        }
    }

    #[test]
    fn a_query_token_never_reaches_a_log_entry() {
        let log = log();
        log.record(
            "git fetch https://host/app.git?private_token=s3cret",
            0,
            0,
            Some(128),
            "fatal: unable to access 'https://host/app.git?private_token=s3cret/': 403",
            EntryTag::default(),
        );
        let entry = log.list().pop().unwrap();
        assert!(!entry.command.contains("s3cret"), "{}", entry.command);
        assert!(!entry.output.contains("s3cret"), "{}", entry.output);
        assert!(!log.redact("see https://h/x#s3cret").contains("s3cret"));
    }

    #[test]
    fn a_new_redaction_reaches_entries_already_kept() {
        let log = log();
        log.record(
            "git push",
            0,
            0,
            Some(0),
            "token abc123 used",
            EntryTag::default(),
        );
        log.add_redaction("abc123".into());
        log.add_redaction(String::new());
        assert_eq!(log.list()[0].output, "token [redacted] used");
        assert_eq!(log.redact("abc123"), "[redacted]");
    }

    #[test]
    fn the_listener_may_read_the_log() {
        let seen = Arc::new(AtomicUsize::new(0));
        let log = Arc::new_cyclic(|weak: &std::sync::Weak<OpLog>| {
            let (weak, seen) = (weak.clone(), seen.clone());
            OpLog::new(move |_| {
                let len = weak.upgrade().unwrap().list().len();
                seen.store(len, Ordering::SeqCst);
            })
        });
        log.record("git a", 0, 0, None, "", EntryTag::default());
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }
}

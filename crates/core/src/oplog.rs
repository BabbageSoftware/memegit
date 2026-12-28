//! The operation log: every Git command GitPerseus ran, what it printed, and how it
//! ended. Shown to the person and possibly pasted into bug reports, so nothing a
//! secret could hide in is stored unredacted.
//!
//! `scrub` is the one redaction: registered secrets first, then the user part, query and
//! fragment of every word holding `://` (an address without `://`, such as
//! `user@host:path`, is left as it is); the order matters (see `scrub`). Text is redacted
//! before it is capped, so a cut never splits a secret into pieces that no longer match. A
//! secret is registered with `OpLog::add_redaction` (a prompt's secret answer, the GitHub
//! token and device code) and is never unregistered.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};

/// How many entries the log keeps; older ones are dropped.
pub const MAX_ENTRIES: usize = 500;

/// The most output kept per entry, in bytes: the first [`HEAD_BYTES`] and the rest
/// from the end, where Git puts its verdict.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// How much of the start of a long output is kept; the rest of `MAX_OUTPUT_BYTES` comes
/// from the end.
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
    /// How long the command ran, in milliseconds.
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
    /// The repository's tab id, as `OpLogEntry::repo`.
    pub repo: Option<u32>,
    /// The step's number, as `OpLogEntry::step`.
    pub step: Option<u32>,
    /// Whether it is the step's main command, as `OpLogEntry::main`.
    pub main: bool,
}

/// The log of the commands GitPerseus ran, newest last.
pub struct OpLog {
    /// The kept entries, oldest first, at most `MAX_ENTRIES`; every one already redacted.
    entries: Mutex<VecDeque<OpLogEntry>>,
    /// The secrets registered with this log, in the order registered (the order `scrub`
    /// replaces them in). Never shown, never serialised.
    secrets: RwLock<Vec<String>>,
    /// The `seq` the next entry gets.
    next_seq: AtomicU64,
    /// Called with each entry once it is kept, outside the entries' lock.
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

    /// The kept entries, locked; taken even after a thread panicked holding them.
    fn entries(&self) -> MutexGuard<'_, VecDeque<OpLogEntry>> {
        // Entries are replaced whole, so one left by a panic is still consistent.
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Removes each secret, then the user-info part, the query and the fragment of every URL
/// (`https://user:token@host/x?private_token=t#f` becomes `https://host/x`).
///
/// The secrets go first because stripping changes the text: a registered secret that holds
/// a whole address with its user part would no longer match once that part became `[…]@`,
/// and a token inside it would be masked piecemeal. Secrets are replaced in the order they
/// were registered.
fn scrub(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for secret in secrets {
        out = out.replace(secret.as_str(), REDACTED);
    }
    strip_url_credentials(&out)
}

/// Takes the user part, the query and the fragment out of every word of `text` that holds
/// `://`. A word ends at a space, a line break, a quote, `<` or `>` (a tab does not end it:
/// it is taken as part of a password; Git's own output separates with spaces and line
/// breaks). In a word holding `://`, the user part is read as a remote's address is read
/// (without the local-path test: a word is not one address;
/// [`crate::write::remote_address::user_part_of_text`]), dropped whole, a sign-in name too,
/// and marked `[…]@` so the host that follows is not taken for the address's own (not when
/// it is a plain name: what follows its `@` is the host, written as before); then
/// the query and fragment go, decided on the original word
/// ([`crate::write::remote_address::without_user`]). A word without `://` (an email
/// address, `user@host:path` in prose) is left as it is. A second pass gives the same
/// text. Linear in `text`.
fn strip_url_credentials(text: &str) -> String {
    use crate::write::remote_address::{is_plain_name, user_part_of_text, without_user};
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let word_len = rest
            .find([' ', '\n', '\r', '"', '\'', '<', '>'])
            .unwrap_or(rest.len());
        let (word, after) = rest.split_at(word_len);
        if word.contains("://") {
            let dropped = user_part_of_text(word).map(|(scheme, at, _)| (scheme, at));
            // A plain name dropped: what follows the `@` is the host, so no marker.
            let marker = match dropped {
                Some((scheme, at)) if is_plain_name(&word[scheme..at]) => "",
                _ => "[…]@",
            };
            out.push_str(&without_user(word, dropped, marker));
        } else {
            out.push_str(word);
        }
        // The character that ended the word, as it was.
        let sep_len = after.chars().next().map_or(0, char::len_utf8);
        out.push_str(&after[..sep_len]);
        rest = &after[sep_len..];
    }
    out
}

/// Keeps at most [`MAX_OUTPUT_BYTES`]: the start and the end, with a note between.
/// Called only on text already redacted, so a cut cannot leave half a secret unmatched.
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

/// The nearest character boundary of `s` at or before `i`.
fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The nearest character boundary of `s` at or after `i`.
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
            (
                "https://u:tok@github.com/a.git",
                "https://[…]@github.com/a.git",
            ),
            (
                "fetch from http://tok@host:8080 done",
                "fetch from http://host:8080 done",
            ),
            (
                "'ssh://git@host/x' and https://h/p@q",
                "'ssh://host/x' and https://[…]@q",
            ),
            ("git@github.com:o/r.git", "git@github.com:o/r.git"),
            ("no url here", "no url here"),
            (
                "fatal: repository 'https://host/app.git?private_token=s3cret' not found",
                "fatal: repository 'https://host/app.git' not found",
            ),
            (
                "From https://u:p@host/x.git#frag\n * branch main",
                "From https://[…]@host/x.git\n * branch main",
            ),
            ("https://host?t=s3cret and more", "https://host and more"),
            ("ssh://git@host/x?a=1#b x", "ssh://host/x x"),
            // A plain name dropped: what follows the `@` is the host, so no marker, as
            // `main` wrote it.
            (
                "git remote add -- r5 ssh://git@github.com/o/r.git",
                "git remote add -- r5 ssh://github.com/o/r.git",
            ),
            ("https://user@host/x", "https://host/x"),
            ("git+ssh://git@host/x", "git+ssh://host/x"),
            (
                "https://ghp_x@github.com/o/r.git",
                "https://github.com/o/r.git",
            ),
            ("https://h/a https://h/b?t=1", "https://h/a https://h/b"),
            // R1: the query is cut on the original word, though its `://` was dropped.
            ("(https://u@h/x?token=S3CRET)", "[…]@h/x"),
            ("url=https://u@h/x?private_token=S3CRET", "[…]@h/x"),
            ("foo_bar://u@h/x?t=S3CRET", "[…]@h/x"),
            // I1: the host after a dropped part is marked, not passed off as the host.
            (
                "remote:      https://github.com/o/r/pull/new/dependabot/npm_and_yarn/@types/node-20",
                "remote:      https://[…]@types/node-20",
            ),
            ("http://localhost:3000/a@b", "http://[…]@b"),
            // The local-path rule is for an address, not for a word of running text.
            ("/x\thttps://u:p@h/y", "[…]@h/y"),
            ("/Users/me/repo\thttps://u:p@h/x", "[…]@h/x"),
        ];
        for (input, expected) in cases {
            assert_eq!(strip_url_credentials(input), expected, "{input}");
        }
    }

    #[test]
    fn a_second_pass_gives_the_same_text() {
        let table: serde_json::Value =
            serde_json::from_str(crate::write::remote_address::tests::table_text()).unwrap();
        let mut texts: Vec<String> = table["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["address"].as_str().unwrap().to_string())
            .collect();
        texts.extend(
            crate::write::remote_address::tests::generated(
                &crate::write::remote_address::tests::printable(),
                5_000,
            )
            .into_iter()
            .map(|g| g.address),
        );
        texts.push("(https://u@h/x?token=S3CRET) https://[…]@h/x https://a@b@[…]@c".into());
        for text in texts {
            let once = strip_url_credentials(&text);
            assert_eq!(strip_url_credentials(&once), once, "{text:?}");
        }
    }

    #[test]
    fn the_address_table_shared_with_the_interface() {
        #[derive(serde::Deserialize)]
        struct Case {
            address: String,
            log: String,
            pw: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct Table {
            cases: Vec<Case>,
        }
        let table: Table =
            serde_json::from_str(crate::write::remote_address::tests::table_text()).unwrap();
        let mut wrong = Vec::new();
        for case in &table.cases {
            let logged = strip_url_credentials(&case.address);
            if logged != case.log {
                wrong.push(format!(
                    "{:?}: {logged:?} (want {:?})",
                    case.address, case.log
                ));
            }
            if let Some(pw) = case.pw.as_deref().filter(|_| case.address.contains("://")) {
                assert!(!logged.contains(pw), "{:?}", case.address);
            }
            // In running text too: after a quote, before a period and a quote.
            let text = format!("fatal: unable to access '{}': 403.", case.address);
            let want = format!("fatal: unable to access '{}': 403.", case.log);
            assert_eq!(strip_url_credentials(&text), want, "{:?}", case.address);
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn text_without_credentials_comes_out_byte_for_byte() {
        for text in [
            "From https://github.com/octo/app.git\n * branch main -> FETCH_HEAD",
            "git fetch -- origin https://github.com/octo/app.git",
            "ssh://github.com/octo/app.git",
            "ssh://github.com:22/octo/app.git",
            "git@github.com:octo/app.git",
            "deploy@host.example:team/app.git",
            "/Users/me/src/a@b:c/app.git",
            "file:///Users/me/src/app.git",
            "C:\\Users\\me\\a@b:c\\app.git",
            "C:/Users/me/a@b:c/app.git",
            "Merge pull request #12 from octo/fix\n\nCo-Authored-By: Ann <ann@example.com>",
            "ssh me@host and then run it",
            "fatal: repository 'https://github.com/octo/app.git' not found",
            "See https://github.com/octo/app.git. Then retry.",
            "see \"https://github.com/octo/app.git\" and <https://host/x>",
            "https://[::1]:8443/x and https://host:8443/x",
            "write to user@host or ssh://github.com/o/r.git",
            "one\ttab\tbetween words: a@b.c",
        ] {
            assert_eq!(strip_url_credentials(text), text);
            let log = log();
            log.record(text, 0, 0, Some(0), text, EntryTag::default());
            let entry = log.list().pop().unwrap();
            assert_eq!(entry.command, text);
            assert_eq!(entry.output, text);
        }
    }

    #[test]
    fn a_registered_token_inside_an_address_of_each_shape_is_masked() {
        for shape in [
            "https://u:TOKEN@host/x",
            "https://u:TOKEN?w@host/x",
            "https://u:TOKEN#w@host/x",
            "https://u:TOKEN/w@host/x",
            "https://h?x:TOKEN@host/x",
            "https://h?x:TOKEN@host",
            "https://u#x:TOKEN@host",
            "https://u?x:TOKEN@host?q",
            "https://u?x:TOKEN@host#f",
            "https://host?q=u:TOKEN@x",
            "https://u?x:TOKEN/w@host/x",
            "https://u:TOKEN:12345/w@host/x",
            "https://u:TOKEN\tw@host/x",
            "u:TOKEN@host:path",
            "u:TOKEN/w@host:path",
            "https://u:x@TOKEN//ys@host/x",
            "https://u:12/TOKEN@host/x",
            "ssh://u:12345?TOKEN@host/x",
            "u:TOKEN@host:a://b",
            "foo_bar://u:TOKEN@h/x",
            "1https://u:TOKEN/w@h/x",
            "https://TOKEN@github.com/o/r.git",
        ] {
            let token = "tok_9f8e7d6c";
            let address = shape.replace("TOKEN", token);
            let log = log();
            // A registered secret that holds the whole address is masked whole (registered
            // first, so the token inside it is not masked before it is).
            log.add_redaction(format!("[{address}]"));
            log.add_redaction(token.into());
            for text in [
                format!("git remote set-url -- origin {address}"),
                format!("fatal: unable to access '{address}/': 403"),
                format!("[{address}]"),
            ] {
                let redacted = log.redact(&text);
                assert!(!redacted.contains(token), "{text} gave {redacted}");
                log.record(&text, 0, 0, Some(1), &text, EntryTag::default());
                let entry = log.list().pop().unwrap();
                assert!(!entry.command.contains(token), "{}", entry.command);
                assert!(!entry.output.contains(token), "{}", entry.output);
            }
            assert_eq!(log.redact(&format!("[{address}]")), REDACTED);
        }
    }

    #[test]
    fn a_generated_user_part_never_reaches_the_log() {
        use crate::write::remote_address::tests::{
            assert_token_hidden, generated, printable, query_cut_by_hand, shows_dropped,
        };
        // Every printable character but those that end a word in running text: the space
        // and `"'<>`.
        let chars: Vec<u8> = printable()
            .into_iter()
            .filter(|c| !b" \"'<>".contains(c))
            .collect();
        let mut dropped = 0;
        for g in generated(&chars, 20_000) {
            let text = format!("fatal: unable to access '{}': 403", g.address);
            let word = strip_url_credentials(&text)
                .strip_prefix("fatal: unable to access '")
                .and_then(|t| t.strip_suffix("': 403"))
                .map(str::to_string)
                .unwrap_or_else(|| panic!("{:?}", g.address));
            assert_eq!(word, strip_url_credentials(&g.address), "{:?}", g.address);
            if !g.address.contains("://") {
                // A word without `://` is left as it is (an email address, `user@host`).
                assert_eq!(word, g.address);
                continue;
            }
            // (a) the user part dropped whole (a sign-in name too, and with no local-path
            // test: a word is not one address), marked `[…]@` unless it is a plain name
            // (then what follows the `@` is the host); then the query and fragment, cut on
            // the original word.
            let plain = !g.user.is_empty()
                && g.user
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
            let marker = if plain { "" } else { "[…]@" };
            let want = query_cut_by_hand(&g, true, marker);
            assert_eq!(word, want, "{:?}", g.address);
            // (b) no 3 characters of the dropped part, nor of a query token.
            let marked = format!("{}{marker}", g.scheme);
            assert!(
                !shows_dropped(&word, &g.user, &marked, &g.after),
                "{:?}",
                g.address
            );
            assert_token_hidden(&g, &word);
            dropped += 1;
        }
        assert!(dropped > 10_000);
    }

    #[test]
    fn a_long_word_is_stripped_whole() {
        // It returns, the whole user part gone. No time bound: the loop takes each word
        // once, and within a word runs a fixed number of `find`/`rfind` passes.
        let user: String = "a:?#/@[".repeat(1_429).chars().take(10_000).collect();
        let text = format!("x https://{user}@host/x y");
        assert_eq!(strip_url_credentials(&text), "x https://[…]@host/x y");
        // One word of 100,000 characters holding 25,000 `://`: read once, where reading
        // each `://` to the end of the word was quadratic.
        let text = format!("{}@h", "a://".repeat(25_000));
        assert_eq!(strip_url_credentials(&text), "a://[…]@h");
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

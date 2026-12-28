//! Blame: which commit last changed each line of one file, as Git's own `git blame` finds
//! it (`-w` off, the person's ignored-revisions files not read), run through
//! [`git_read`](super::git_read).
//!
//! What is blamed is the file as the diff view shows it: its version in a commit, or in
//! the working tree (`git diff`'s new side), or in the index (`git diff --cached`'s new
//! side, given to Git on standard input). Lines not yet in a commit are marked
//! `uncommitted`. The content is read first, in-process, and refused, with no Git run,
//! when it is not text the diff would show: larger than [`MAX_DIFF_BYTES`] or with more
//! than [`MAX_DIFF_INPUT_LINES`] lines, binary (Git's test), or not a file at all. The
//! working tree's and the index's versions are refused too when a filter driver applies to
//! the path ([`BlameRefusal::Filtered`]): Git would run it on them. The bytes checked are
//! the bytes Git blames: they reach it on standard input (`--contents -`), so a file that
//! changes on disk meanwhile is never read again.
//!
//! A path HEAD does not have (a new file, or one renamed and not committed yet) is not
//! given to Git: every line is "not committed yet".
//!
//! The commands (`--incremental` prints which lines each commit owns and no line content,
//! so a file's bytes, its line endings or its encoding never reach the parser), what they
//! print read up to [`MAX_OUTPUT`]:
//!
//! ```text
//! git --literal-pathspecs blame --incremental --no-textconv --no-ignore-revs-file --encoding=UTF-8 <oid> -- <path>
//! git --literal-pathspecs blame --incremental --no-textconv --no-ignore-revs-file --encoding=UTF-8 --contents - -- <path>
//! ```

use std::collections::HashMap;

use gix::bstr::{BStr, ByteSlice};
use gix::index::entry::Stage;
use gix::objs::tree::EntryKind;
use serde::{Deserialize, Serialize};

use super::commits::parse_oid;
use super::diff::{self, Content, Disk, MAX_DIFF_BYTES, MAX_DIFF_INPUT_LINES, WorktreeSide};
use super::git_read::{self, GitJob, GitPrinted, GitRead, Printed, is_full_oid};
use super::history::author_time;
use super::read_error;
use crate::{CoreError, ErrorKind, Repo, Result};

/// Which version of the file is blamed.
#[derive(Deserialize, specta::Type, Clone, Debug, PartialEq)]
pub enum BlameOf {
    /// The file in this commit (a full id).
    Commit(String),
    /// The new side of a working-tree diff: the working tree (`Unstaged`) or the index
    /// (`Staged`).
    Worktree(WorktreeSide),
}

/// A commit that owns lines of the file.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct BlameCommit {
    /// The full id; all zeros for lines not committed yet.
    pub oid: String,
    /// The author's name, decoded lossily: repository text. Empty when `uncommitted`.
    pub author: String,
    /// The author's e-mail without its angle brackets, decoded lossily. Empty when
    /// `uncommitted`.
    pub email: String,
    /// Author time, seconds since the Unix epoch.
    // `i32` only selects the TypeScript type `number`, as for `CommitDetails::time`.
    #[specta(type = i32)]
    pub time: i64,
    /// The message's subject, decoded lossily. Empty when `uncommitted`.
    pub summary: String,
    /// The lines are in the working tree or the index only, not in a commit.
    pub uncommitted: bool,
}

/// Consecutive lines that one commit owns.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlameBlock {
    /// The first line, 1-based, in the version blamed.
    pub start: u32,
    /// How many lines; at least 1.
    pub lines: u32,
    /// The owner: an index into `Blame::commits`.
    pub commit: u32,
}

/// Which commit owns each line of the file.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct Blame {
    /// The file's lines.
    pub lines: u32,
    /// Each commit that owns a line, once.
    pub commits: Vec<BlameCommit>,
    /// Every line in exactly one block, in line order; two blocks next to each other
    /// never have the same commit.
    pub blocks: Vec<BlameBlock>,
}

/// Why a file is not blamed.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Debug)]
pub enum BlameRefusal {
    /// Larger than the diff view shows: `bytes` is its size.
    TooLarge {
        /// The size in bytes (as on disk for a working-tree file not read).
        // `u32` only selects the TypeScript type `number`, as for `DiffBody::TooLarge`.
        #[specta(type = u32)]
        bytes: u64,
    },
    /// More lines than the diff view compares ([`MAX_DIFF_INPUT_LINES`]).
    TooManyLines,
    /// Binary content (a NUL byte in its first 8,000 bytes, Git's test).
    Binary,
    /// Not a file there: absent, a folder, a symbolic link, a submodule or a special file.
    NotAFile,
    /// A filter driver (`filter.<name>.clean`, `smudge` or `process`, such as Git LFS's)
    /// applies to the path, and the version is the working tree's or the index's: Git
    /// would run the driver on it.
    Filtered,
    /// The repository is a partial clone and Git failed, most likely for objects it does not
    /// have: GitPerseus never lets a read fetch them.
    PartialClone,
    /// Git printed more than [`MAX_OUTPUT`] for it.
    TooMuchOutput,
}

/// The most bytes `git blame --incremental` may print: 64 MiB. A blame prints about 130
/// bytes for each run of lines of one commit, plus each commit's details once: 1.9 MB for
/// 20,000 lines of 500 commits, about 26 MB for the [`MAX_DIFF_INPUT_LINES`] limit with
/// every line its own run.
pub const MAX_OUTPUT: usize = 64 << 20;

/// What a blame read answers: the blame, or why there is none.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub enum BlameAnswer {
    /// Which commit owns each line.
    Blamed(Blame),
    /// The file is not blamed, and why.
    Refused(BlameRefusal),
}

/// Blames `path` (a repo-relative path from the interface) as `of` says: planned, run and
/// parsed in one go. The app plans and parses on a blocking thread instead
/// ([`plan_blame`], [`BlameJob`]).
///
/// `PathOutsideRepo` for a path [`Repo::check_relative`] refuses; `Internal` for an id that
/// is not a full commit id or a commit that is not there; a [`BlameAnswer::Refused`] for
/// content that is not blamed (see the module's documentation); `Cancelled`, `GitFailed`
/// or `Io` as [`git_read`](super::git_read) runs Git, `GitFailed` too for output the
/// parser refuses.
pub async fn blame(
    repo: &Repo,
    read: &GitRead<'_>,
    path: &str,
    of: &BlameOf,
) -> Result<BlameAnswer> {
    match plan_blame(repo, path, of)? {
        BlameStep::Done(answer) => Ok(answer),
        BlameStep::Run(job) => {
            let printed = job.run(read).await?;
            job.finish(printed)
        }
    }
}

/// What a blame needs: nothing more (`Done`: refused, empty, or all not committed), or a
/// Git run.
pub enum BlameStep {
    /// The answer, found without Git.
    Done(BlameAnswer),
    /// The run that blames it.
    Run(BlameJob),
}

/// A planned blame: its Git run, then [`BlameJob::finish`] on what it printed.
pub struct BlameJob {
    /// The run.
    git: GitJob,
    /// The lines of the version blamed.
    lines: u32,
}

/// Plans `blame`, reading the repository in-process (blocking): the path checked, the
/// version read and checked, the command built with the bytes to blame.
pub fn plan_blame(repo: &Repo, path: &str, of: &BlameOf) -> Result<BlameStep> {
    repo.check_relative(path)?;
    let path = git_read::git_path(path);
    let refused = |r| Ok(BlameStep::Done(BlameAnswer::Refused(r)));
    let gix = repo.gix_for_read()?;
    let content = match content_of(repo, &gix, &path, of)? {
        Ok(content) => content,
        Err(refusal) => return refused(refusal),
    };
    let lines = line_count(&content.bytes);
    if lines as usize > MAX_DIFF_INPUT_LINES {
        return refused(BlameRefusal::TooManyLines);
    }
    if lines == 0 {
        return Ok(BlameStep::Done(BlameAnswer::Blamed(Blame {
            lines,
            commits: Vec::new(),
            blocks: Vec::new(),
        })));
    }
    if !content.in_head {
        return Ok(BlameStep::Done(BlameAnswer::Blamed(not_committed(
            lines,
            content.time,
        ))));
    }
    let mut args: Vec<String> = [
        "blame",
        "--incremental",
        "--no-textconv",
        "--no-ignore-revs-file",
        "--encoding=UTF-8",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let mut stdin = None;
    match of {
        BlameOf::Commit(oid) => args.push(parse_oid(oid)?.to_string()),
        BlameOf::Worktree(_) => {
            args.extend(["--contents".into(), "-".into()]);
            stdin = Some(content.bytes);
        }
    }
    args.extend(["--".into(), path]);
    Ok(BlameStep::Run(BlameJob {
        git: GitJob {
            workdir: repo.workdir().to_path_buf(),
            args,
            stdin,
            max_stdout: MAX_OUTPUT,
            what: "who changed each line",
            partial: git_read::is_partial_clone(&gix),
        },
        lines,
    }))
}

impl BlameJob {
    /// Runs the blame's Git command (see [`GitJob::run`]).
    pub async fn run(&self, read: &GitRead<'_>) -> Result<GitPrinted> {
        self.git.run(read).await
    }

    /// The answer from what the run printed (blocking: parses up to [`MAX_OUTPUT`]).
    pub fn finish(self, printed: GitPrinted) -> Result<BlameAnswer> {
        match printed.0 {
            Printed::Out(out) => parse_incremental(&out, self.lines).map(BlameAnswer::Blamed),
            Printed::TooMuch => Ok(BlameAnswer::Refused(BlameRefusal::TooMuchOutput)),
            Printed::NotHere(_) => Ok(BlameAnswer::Refused(BlameRefusal::PartialClone)),
        }
    }
}

/// The content blamed, and whether Git can blame it: whether HEAD (or, for a commit, the
/// commit itself) has the path. Lines of a path HEAD does not have are all uncommitted.
struct Blamed {
    /// The bytes as stored or on disk.
    bytes: Vec<u8>,
    /// Git can blame the path (`git blame` refuses a path that is not in HEAD).
    in_head: bool,
    /// The time to give lines not committed yet: now.
    time: i64,
}

/// Reads the version of `path` (in Git's form) that `of` names, or why it is not blamed.
fn content_of(
    repo: &Repo,
    gix: &gix::Repository,
    path: &str,
    of: &BlameOf,
) -> Result<std::result::Result<Blamed, BlameRefusal>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let key: &BStr = path.as_bytes().as_bstr();
    let bytes = match of {
        BlameOf::Commit(oid) => {
            let id = parse_oid(oid)?;
            let commit = gix
                .try_find_object(id)
                .map_err(|e| read_error("Could not read the commit.", e))?
                .and_then(|o| o.try_into_commit().ok())
                .ok_or_else(|| {
                    CoreError::new(
                        ErrorKind::Internal,
                        format!("{oid} is not a commit in this repository."),
                    )
                })?;
            let tree = commit
                .tree()
                .map_err(|e| read_error(format!("Commit {oid} could not be read."), e))?;
            let entry = tree
                .lookup_entry_by_path(path)
                .map_err(|e| read_error(format!("Could not look up {path:?}."), e))?;
            match entry.filter(|e| is_file(e.mode().kind())) {
                Some(e) => blob(gix, e.object_id())?,
                None => return Ok(Err(BlameRefusal::NotAFile)),
            }
        }
        BlameOf::Worktree(side) => {
            let index = gix
                .index_or_empty()
                .map_err(|e| read_error("Could not read the index.", e))?;
            if diff::filter_driver_applies(gix, &index, path)? {
                return Ok(Err(BlameRefusal::Filtered));
            }
            match side {
                WorktreeSide::Staged => {
                    let entry = index
                        .entry_by_path_and_stage(key, Stage::Unconflicted)
                        .filter(|e| {
                            e.mode
                                .to_tree_entry_mode()
                                .is_some_and(|m| is_file(m.kind()))
                        });
                    match entry {
                        Some(e) => blob(gix, e.id)?,
                        None => return Ok(Err(BlameRefusal::NotAFile)),
                    }
                }
                WorktreeSide::Unstaged => match diff::read_worktree(repo.workdir(), path)? {
                    Disk::File(Content::Bytes(data)) => Ok(data),
                    Disk::File(Content::TooLarge(bytes)) => Err(BlameRefusal::TooLarge { bytes }),
                    _ => return Ok(Err(BlameRefusal::NotAFile)),
                },
            }
        }
    };
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(refusal) => return Ok(Err(refusal)),
    };
    if diff::is_binary(&bytes) {
        return Ok(Err(BlameRefusal::Binary));
    }
    let in_head = match of {
        BlameOf::Commit(_) => true,
        BlameOf::Worktree(_) => in_head(gix, path)?,
    };
    Ok(Ok(Blamed {
        bytes,
        in_head,
        time: now,
    }))
}

/// A plain or executable file: what Git blames.
fn is_file(kind: EntryKind) -> bool {
    matches!(kind, EntryKind::Blob | EntryKind::BlobExecutable)
}

/// Blob `id`'s bytes, or [`BlameRefusal::TooLarge`] when its header says it is larger than
/// [`MAX_DIFF_BYTES`] (then it is not read).
fn blob(
    gix: &gix::Repository,
    id: gix::hash::ObjectId,
) -> Result<std::result::Result<Vec<u8>, BlameRefusal>> {
    let size = gix
        .find_header(id)
        .map_err(|e| read_error("Could not read the file.", e))?
        .size();
    if size > MAX_DIFF_BYTES {
        return Ok(Err(BlameRefusal::TooLarge { bytes: size }));
    }
    let mut found = gix
        .find_blob(id)
        .map_err(|e| read_error("Could not read the file.", e))?;
    Ok(Ok(std::mem::take(&mut found.data)))
}

/// Whether HEAD's commit has a file at `path`; false on a branch with no commits yet.
fn in_head(gix: &gix::Repository, path: &str) -> Result<bool> {
    let head = gix
        .head()
        .map_err(|e| read_error("Could not read HEAD.", e))?;
    if head.is_unborn() {
        return Ok(false);
    }
    let tree = gix
        .head_tree()
        .map_err(|e| read_error("Could not read HEAD's files.", e))?;
    let entry = tree
        .lookup_entry_by_path(path)
        .map_err(|e| read_error(format!("Could not look up {path:?}."), e))?;
    Ok(entry.is_some_and(|e| is_file(e.mode().kind())))
}

/// How many lines `data` has, as Git counts them: each `\n` ends one, and text after the
/// last `\n` is one more. A `\r` before a `\n` is part of its line.
pub(crate) fn line_count(data: &[u8]) -> u32 {
    let ends = data.iter().filter(|b| **b == b'\n').count();
    let tail = usize::from(data.last().is_some_and(|b| *b != b'\n'));
    u32::try_from(ends + tail).unwrap_or(u32::MAX)
}

/// Every one of `lines` lines owned by one entry for what is not committed yet.
fn not_committed(lines: u32, time: i64) -> Blame {
    Blame {
        lines,
        commits: vec![uncommitted_commit(time)],
        blocks: vec![BlameBlock {
            start: 1,
            lines,
            commit: 0,
        }],
    }
}

/// The owner of lines not committed yet, as the interface shows it: no name, no subject.
fn uncommitted_commit(time: i64) -> BlameCommit {
    BlameCommit {
        oid: "0".repeat(40),
        author: String::new(),
        email: String::new(),
        time,
        summary: String::new(),
        uncommitted: true,
    }
}

/// What one commit's lines in `--incremental` output said about it.
#[derive(Default)]
struct Seen {
    /// `author`.
    author: Option<String>,
    /// `author-mail`, angle brackets removed.
    email: Option<String>,
    /// `author-time`.
    time: Option<i64>,
    /// `summary`.
    summary: Option<String>,
}

/// Parses `git blame --incremental` output for a file of `lines` lines, strictly.
///
/// Each entry is a line `<id> <source line> <line> <count>`, then the commit's details the
/// first time it appears (`author`, `author-mail`, `author-time`, `author-tz`, `committer…`,
/// `summary`, and `boundary`, `previous`), and ends with a `filename` line. Refused whole
/// (`GitFailed`): a line that is none of these, a number that is not one, a commit first
/// seen without its author, time or subject, lines owned twice, and lines owned by no
/// entry. Keys Git may add later (lowercase letters and `-`) are passed over.
pub(crate) fn parse_incremental(out: &[u8], lines: u32) -> Result<Blame> {
    let malformed = || {
        CoreError::new(
            ErrorKind::GitFailed,
            "Git printed a blame GitPerseus does not understand.",
        )
    };
    let mut text = out;
    match text.last() {
        None => return Err(malformed()),
        Some(b'\n') => text = &text[..text.len() - 1],
        Some(_) => return Err(malformed()),
    }
    let number = |b: &[u8]| -> Option<u32> {
        (!b.is_empty() && b.len() <= 10 && b.iter().all(u8::is_ascii_digit))
            .then(|| std::str::from_utf8(b).ok()?.parse().ok())
            .flatten()
    };
    // Each commit once, in the order first seen, with what was said about it.
    let mut order: Vec<(&[u8], Seen)> = Vec::new();
    let mut index_of: HashMap<&[u8], usize> = HashMap::new();
    // (first line, count, commit index)
    let mut owned: Vec<(u32, u32, usize)> = Vec::new();
    let mut entry: Option<usize> = None;
    for line in text.split(|b| *b == b'\n') {
        let Some(open) = entry else {
            // An entry's first line.
            let parts: Vec<&[u8]> = line.split(|b| *b == b' ').collect();
            let [oid, source, start, count] = parts.as_slice() else {
                return Err(malformed());
            };
            let (Some(source), Some(start), Some(count)) =
                (number(source), number(start), number(count))
            else {
                return Err(malformed());
            };
            if !is_full_oid(oid) || source == 0 || start == 0 || count == 0 {
                return Err(malformed());
            }
            let end = start.checked_add(count - 1).ok_or_else(malformed)?;
            if end > lines {
                return Err(malformed());
            }
            let index = *index_of.entry(oid).or_insert_with(|| {
                order.push((oid, Seen::default()));
                order.len() - 1
            });
            owned.push((start, count, index));
            entry = Some(index);
            continue;
        };
        let (key, value) = match line.find_byte(b' ') {
            Some(at) => (&line[..at], &line[at + 1..]),
            None => (line, &b""[..]),
        };
        if key.is_empty() || !key.iter().all(|b| b.is_ascii_lowercase() || *b == b'-') {
            return Err(malformed());
        }
        let details = &mut order[open].1;
        let lossy = |b: &[u8]| b.to_str_lossy().into_owned();
        match key {
            b"filename" => {
                if value.is_empty() {
                    return Err(malformed());
                }
                if details.author.is_none() || details.time.is_none() || details.summary.is_none() {
                    return Err(malformed());
                }
                entry = None;
            }
            b"author" => details.author = Some(lossy(value)),
            b"author-mail" => {
                let inner = value
                    .strip_prefix(b"<")
                    .and_then(|v| v.strip_suffix(b">"))
                    .unwrap_or(value);
                details.email = Some(lossy(inner));
            }
            b"author-time" => details.time = Some(author_time(value).ok_or_else(malformed)?),
            b"summary" => details.summary = Some(lossy(value)),
            b"previous" => {
                let oid = value.split(|b| *b == b' ').next().unwrap_or_default();
                if !is_full_oid(oid) {
                    return Err(malformed());
                }
            }
            // `boundary`, the committer's fields, `author-tz` and keys added later.
            _ => {}
        }
    }
    if entry.is_some() {
        return Err(malformed());
    }
    owned.sort_unstable_by_key(|(start, _, _)| *start);
    let mut next = 1u32;
    let mut blocks: Vec<BlameBlock> = Vec::new();
    for (start, count, index) in owned {
        if start != next {
            return Err(malformed());
        }
        next = start + count;
        let commit = index as u32;
        match blocks.last_mut() {
            Some(last) if last.commit == commit => last.lines += count,
            _ => blocks.push(BlameBlock {
                start,
                lines: count,
                commit,
            }),
        }
    }
    if next != lines + 1 {
        return Err(malformed());
    }
    let commits = order
        .into_iter()
        .map(|(oid, details)| {
            let time = details.time.unwrap_or(0);
            if oid.iter().all(|b| *b == b'0') {
                return uncommitted_commit(time);
            }
            BlameCommit {
                oid: oid.to_str_lossy().into_owned(),
                author: details.author.unwrap_or_default(),
                email: details.email.unwrap_or_default(),
                time,
                summary: details.summary.unwrap_or_default(),
                uncommitted: false,
            }
        })
        .collect();
    Ok(Blame {
        lines,
        commits,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const ZERO: &str = "0000000000000000000000000000000000000000";

    /// An entry as Git prints it: details only when `details`.
    fn entry(oid: &str, start: u32, count: u32, details: bool) -> String {
        let mut out = format!("{oid} {start} {start} {count}\n");
        if details {
            out.push_str(&format!(
                "author Ann\nauthor-mail <a@x>\nauthor-time 1700000000\nauthor-tz +0000\n\
                 committer Ann\ncommitter-mail <a@x>\ncommitter-time 1700000000\n\
                 committer-tz +0000\nsummary Subject of {oid}\n"
            ));
        }
        out.push_str("previous 1111111111111111111111111111111111111111 f\nfilename f\n");
        out
    }

    #[test]
    fn entries_become_blocks_in_line_order_with_neighbours_of_one_commit_joined() {
        let out = [
            entry(B, 3, 2, true),
            entry(A, 1, 1, true),
            entry(A, 2, 1, false),
            entry(ZERO, 5, 1, true),
        ]
        .concat();
        let blame = parse_incremental(out.as_bytes(), 5).unwrap();
        let blocks: Vec<_> = blame
            .blocks
            .iter()
            .map(|b| {
                (
                    b.start,
                    b.lines,
                    blame.commits[b.commit as usize].oid.as_str(),
                )
            })
            .collect();
        assert_eq!(blocks, [(1, 2, A), (3, 2, B), (5, 1, ZERO)]);
        let first = &blame.commits[blame.blocks[0].commit as usize];
        assert_eq!(
            (first.author.as_str(), first.email.as_str(), first.time),
            ("Ann", "a@x", 1_700_000_000)
        );
        assert_eq!(first.summary, format!("Subject of {A}"));
        let last = &blame.commits[blame.blocks[2].commit as usize];
        assert!(last.uncommitted);
        assert_eq!(last.author, "");
    }

    #[test]
    fn malformed_blame_output_is_refused() {
        let good = entry(A, 1, 2, true);
        let cases: Vec<(String, u32)> = vec![
            (String::new(), 2),
            (good.trim_end().to_string(), 2),
            (good.clone(), 3),
            (good.clone(), 1),
            ([good.clone(), entry(A, 2, 1, false)].concat(), 2),
            (good.replace("1 1 2", "1 1 x"), 2),
            (good.replace("1 1 2", "1 0 2"), 2),
            (good.replace("1 1 2", "1 1 0"), 2),
            (good.replace(A, "1111"), 2),
            (good.replace("author Ann\n", ""), 2),
            (good.replace("summary", "Summary"), 2),
            (good.replace("filename f\n", ""), 2),
            (
                good.replace("author-time 1700000000", "author-time soon"),
                2,
            ),
            (entry(A, 1, 2, false), 2),
            (format!("{good}stray\n"), 2),
        ];
        for (case, lines) in cases {
            let err = parse_incremental(case.as_bytes(), lines).unwrap_err();
            assert_eq!(err.kind, ErrorKind::GitFailed, "{case:?}");
        }
    }

    #[test]
    fn a_key_git_may_add_later_is_passed_over() {
        let out = entry(A, 1, 1, true).replace("filename", "new-key value\nfilename");
        assert_eq!(
            parse_incremental(out.as_bytes(), 1).unwrap().blocks.len(),
            1
        );
    }

    #[test]
    fn an_author_time_past_the_year_9999_does_not_refuse_the_blame() {
        let out =
            entry(A, 1, 1, true).replace("author-time 1700000000", "author-time 99999999999999");
        let blame = parse_incremental(out.as_bytes(), 1).unwrap();
        assert_eq!(blame.commits[0].time, crate::read::history::MAX_TIME);
    }

    #[test]
    fn lines_are_counted_as_git_counts_them() {
        assert_eq!(line_count(b""), 0);
        assert_eq!(line_count(b"a"), 1);
        assert_eq!(line_count(b"a\n"), 1);
        assert_eq!(line_count(b"a\r\nb"), 2);
        assert_eq!(line_count(b"\n\n"), 2);
    }
}

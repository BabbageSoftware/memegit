//! One file's history: the commits that changed it, newest first, with renames followed,
//! as `git log --follow` lists them, a page at a time.
//!
//! The walk is Git's own (`--follow` semantics: the file is followed through each rename
//! the walk meets). A page is a run of its own that lists the commits from the start of the
//! walk up to the page's end and keeps only the page: Git's `--skip` does not follow a
//! rename among the commits it skips, so a page that begins past a rename would lose the
//! older name. A page holds [`PAGE`] commits; the walk is never listed past
//! [`MAX_HISTORY`] commits.
//!
//! The command, run through [`git_read`](super::git_read):
//!
//! ```text
//! git --literal-pathspecs log --follow -z --no-color --no-decorate --no-show-signature
//!     --no-mailmap --no-ext-diff --no-textconv --format=%H%x00%at%x00%an%x00%ae%x00%s%x00
//!     --name-status -n <skip + PAGE + 1> <start> -- <path>
//! ```

use gix::bstr::ByteSlice;
use serde::Serialize;

use super::commits::{ChangeKind, head_oid, parse_oid};
use super::git_read::{self, GitRead, is_full_oid};
use crate::{CoreError, ErrorKind, Repo, Result};

/// The most commits one page holds.
pub const PAGE: u32 = 200;
/// The most commits of a file's history that are listed at all.
pub const MAX_HISTORY: u32 = 50_000;

/// One commit that changed the file.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct HistoryCommit {
    /// The commit's full id.
    pub oid: String,
    /// The author's name, decoded lossily: repository text.
    pub author: String,
    /// The author's e-mail, decoded lossily: repository text.
    pub email: String,
    /// Author time, seconds since the Unix epoch.
    // `i32` only selects the TypeScript type `number`, as for `CommitDetails::time`.
    #[specta(type = i32)]
    pub time: i64,
    /// The message's subject (its first paragraph on one line), decoded lossily.
    pub summary: String,
    /// The file's path in this commit (after a rename, the new path), with `/` separators,
    /// decoded lossily: the path to ask this commit's diff of the file with.
    pub path: String,
    /// The path the commit renamed the file from; `None` when it did not rename it.
    pub renamed_from: Option<String>,
    /// How the commit changed the file; `None` when Git showed no change of its own for it
    /// (a merge).
    pub change: Option<ChangeKind>,
}

/// One page of a file's history.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct HistoryPage {
    /// The commit the walk starts at (its full id), to ask the next page from, so that the
    /// pages are of one walk even when HEAD moves meanwhile; `None` when HEAD has no commit.
    pub start: Option<String>,
    /// The page's commits, newest first; empty for a file that never existed there.
    pub commits: Vec<HistoryCommit>,
    /// Older commits follow: ask the next page with `skip` set to `skip + commits.length`.
    pub more: bool,
    /// The walk was not listed past [`MAX_HISTORY`] commits: older ones are not offered.
    pub capped: bool,
}

/// The page of `path`'s history (a repo-relative path from the interface) that begins
/// `skip` commits into the walk from commit `from` (a full id; `None`: HEAD).
///
/// `PathOutsideRepo` for a path [`Repo::check_relative`] refuses; `Internal` for a `from`
/// that is not a full commit id or a `skip` past [`MAX_HISTORY`]; `Cancelled`,
/// `GitFailed` or `Io` as [`git_read`](super::git_read) runs Git. A path that never
/// existed has an empty page.
pub async fn file_history(
    repo: &Repo,
    read: &GitRead<'_>,
    path: &str,
    from: Option<&str>,
    skip: u32,
) -> Result<HistoryPage> {
    repo.check_relative(path)?;
    let start = match from {
        Some(oid) => Some(parse_oid(oid)?.to_string()),
        None => head_oid(repo)?,
    };
    if skip > MAX_HISTORY {
        return Err(CoreError::new(
            ErrorKind::Internal,
            format!("A file's history is listed up to {MAX_HISTORY} commits."),
        ));
    }
    let Some(start) = start else {
        return Ok(HistoryPage {
            start: None,
            commits: Vec::new(),
            more: false,
            capped: false,
        });
    };
    let want = (skip + PAGE).min(MAX_HISTORY);
    let args: Vec<String> = [
        "log",
        "--follow",
        "-z",
        "--no-color",
        "--no-decorate",
        "--no-show-signature",
        "--no-mailmap",
        "--no-ext-diff",
        "--no-textconv",
        "--format=%H%x00%at%x00%an%x00%ae%x00%s%x00",
        "--name-status",
    ]
    .into_iter()
    .map(String::from)
    .chain([
        // One more than the page, to tell whether older commits follow.
        format!("-n{}", want + 1),
        start.clone(),
        "--".into(),
        git_read::git_path(path),
    ])
    .collect();
    let out = git_read::run(read, repo.workdir(), args, None, "the file's history").await?;
    let mut all = parse_log(&out.stdout, path)?;
    let older = all.len() > want as usize;
    all.truncate(want as usize);
    let commits: Vec<HistoryCommit> = all.into_iter().skip(skip as usize).collect();
    let capped = older && want == MAX_HISTORY;
    Ok(HistoryPage {
        start: Some(start),
        commits,
        more: older && !capped,
        capped,
    })
}

/// Parses what the command in the module's documentation prints, starting with the file
/// at `path`. With `-z` every field ends in NUL: a commit's five fields, an empty field,
/// then, when Git shows a change of the file, its status (the first after a `\n`) and one
/// path, or two for a rename or copy (old, new). A merge shows none: it keeps the path of
/// the commit before it in the list.
///
/// Anything else is refused whole (`GitFailed`): an id that is not a full id, a time that
/// is not a number, a status Git does not print, a missing path.
pub(crate) fn parse_log(out: &[u8], path: &str) -> Result<Vec<HistoryCommit>> {
    let malformed = || {
        CoreError::new(
            ErrorKind::GitFailed,
            "Git printed a file history memegit does not understand.",
        )
    };
    let mut fields: Vec<&[u8]> = out.split(|b| *b == 0).collect();
    // The output ends with a NUL, which leaves one empty piece after it.
    match fields.pop() {
        Some([]) => {}
        None => return Ok(Vec::new()),
        Some(_) => return Err(malformed()),
    }
    let lossy = |b: &[u8]| b.to_str_lossy().into_owned();
    let mut current = path.to_string();
    let mut commits = Vec::new();
    let mut at = 0;
    while at < fields.len() {
        let record = fields.get(at..at + 6).ok_or_else(malformed)?;
        let [oid, time, author, email, summary, empty] = record else {
            return Err(malformed());
        };
        if !is_full_oid(oid) || !empty.is_empty() {
            return Err(malformed());
        }
        let time: i64 = std::str::from_utf8(time)
            .ok()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|t| t.parse().ok())
            .ok_or_else(malformed)?;
        at += 6;
        let mut change = None;
        let mut renamed_from = None;
        let mut here = current.clone();
        // The change Git shows for the file: `--follow` limits it to this one file.
        if let Some(first) = fields.get(at)
            && let Some(status) = first.strip_prefix(b"\n")
        {
            let kind = status_kind(status).ok_or_else(malformed)?;
            at += 1;
            let mut take = || -> Result<String> {
                let p = fields
                    .get(at)
                    .filter(|p| !p.is_empty())
                    .ok_or_else(malformed)?;
                at += 1;
                Ok(lossy(p))
            };
            if matches!(status.first(), Some(b'R' | b'C')) {
                let old = take()?;
                here = take()?;
                current = old.clone();
                renamed_from = Some(old);
            } else {
                here = take()?;
                current = here.clone();
            }
            change = Some(kind);
            // Any further change Git listed is refused: `--follow` shows one file.
            if fields.get(at).is_some_and(|f| !is_full_oid(f)) {
                return Err(malformed());
            }
        }
        commits.push(HistoryCommit {
            oid: lossy(oid),
            author: lossy(author),
            email: lossy(email),
            time,
            summary: lossy(summary),
            path: here,
            renamed_from,
            change,
        });
    }
    Ok(commits)
}

/// The kind of change a `--name-status` status names: a letter, and for a rename or copy
/// its similarity (up to three digits). `None` for anything else.
fn status_kind(status: &[u8]) -> Option<ChangeKind> {
    let (letter, score) = status.split_first()?;
    let scored = matches!(letter, b'R' | b'C');
    let score_ok = if scored {
        !score.is_empty() && score.len() <= 3 && score.iter().all(u8::is_ascii_digit)
    } else {
        score.is_empty()
    };
    if !score_ok {
        return None;
    }
    Some(match letter {
        b'A' | b'C' => ChangeKind::Added,
        b'M' => ChangeKind::Modified,
        b'D' => ChangeKind::Deleted,
        b'R' => ChangeKind::Renamed,
        b'T' => ChangeKind::TypeChanged,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const C: &str = "3333333333333333333333333333333333333333";

    /// One record as Git prints it; `change` is the status and its paths, or empty.
    fn record(oid: &str, summary: &str, change: &[&str]) -> Vec<u8> {
        let mut out = format!("{oid}\x0017\x00Ann\x00a@x\x00{summary}\x00\x00").into_bytes();
        for (i, part) in change.iter().enumerate() {
            if i == 0 {
                out.push(b'\n');
            }
            out.extend_from_slice(part.as_bytes());
            out.push(0);
        }
        out
    }

    #[test]
    fn a_rename_is_marked_and_older_commits_have_the_old_path() {
        let out = [
            record(A, "edit", &["M", "new.txt"]),
            record(B, "move", &["R087", "old.txt", "new.txt"]),
            record(C, "first", &["A", "old.txt"]),
        ]
        .concat();
        let commits = parse_log(&out, "new.txt").unwrap();
        let rows: Vec<_> = commits
            .iter()
            .map(|c| {
                (
                    c.summary.as_str(),
                    c.path.as_str(),
                    c.renamed_from.as_deref(),
                    c.change,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("edit", "new.txt", None, Some(ChangeKind::Modified)),
                (
                    "move",
                    "new.txt",
                    Some("old.txt"),
                    Some(ChangeKind::Renamed)
                ),
                ("first", "old.txt", None, Some(ChangeKind::Added)),
            ]
        );
        assert_eq!(commits[0].time, 17);
        assert_eq!(commits[0].author, "Ann");
    }

    #[test]
    fn a_merge_with_no_change_keeps_the_path_before_it() {
        let out = [record(A, "merge", &[]), record(B, "edit", &["M", "f"])].concat();
        let commits = parse_log(&out, "f").unwrap();
        assert_eq!(commits[0].change, None);
        assert_eq!(commits[0].path, "f");
    }

    #[test]
    fn nothing_printed_is_an_empty_history() {
        assert_eq!(parse_log(b"", "f").unwrap(), Vec::new());
    }

    #[test]
    fn malformed_output_is_refused() {
        let good = record(A, "s", &["M", "f"]);
        let mut short_id = good.clone();
        short_id.remove(0);
        let mut no_end = good.clone();
        no_end.pop();
        let bad_time = good.replace_first(b"\x0017\x00", b"\x00x7\x00");
        let bad_status = record(A, "s", &["Q", "f"]);
        let rename_one_path = record(A, "s", &["R100", "f"]);
        let two_files = [record(A, "s", &["M", "f"]), b"M\0g\0".to_vec()].concat();
        let cases: [&[u8]; 7] = [
            &short_id,
            &no_end,
            &bad_time,
            &bad_status,
            &rename_one_path,
            &two_files,
            b"junk\0",
        ];
        for case in cases {
            let err = parse_log(case, "f").unwrap_err();
            assert_eq!(err.kind, ErrorKind::GitFailed, "{case:?}");
        }
    }

    #[test]
    fn a_status_is_a_letter_git_prints_with_a_score_only_for_renames_and_copies() {
        assert_eq!(status_kind(b"M"), Some(ChangeKind::Modified));
        assert_eq!(status_kind(b"R100"), Some(ChangeKind::Renamed));
        assert_eq!(status_kind(b"C075"), Some(ChangeKind::Added));
        assert_eq!(status_kind(b"R"), None);
        assert_eq!(status_kind(b"M1"), None);
        assert_eq!(status_kind(b"R1000"), None);
        assert_eq!(status_kind(b""), None);
    }

    /// `replace_first` for the tests: the first `from` in `self` becomes `to`.
    trait ReplaceFirst {
        /// See the trait.
        fn replace_first(&self, from: &[u8], to: &[u8]) -> Vec<u8>;
    }

    impl ReplaceFirst for Vec<u8> {
        fn replace_first(&self, from: &[u8], to: &[u8]) -> Vec<u8> {
            let at = self.find(from).expect("present");
            [&self[..at], to, &self[at + from.len()..]].concat()
        }
    }
}

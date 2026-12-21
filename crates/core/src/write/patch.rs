//! The patch that stages or unstages chosen lines of one file, built from the file's diff
//! as the core read it, and the proof that the patch says exactly what the file holds.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::read::commits::ChangeKind;
use crate::read::diff::{DiffBody, DiffLine, FileDiff, Hunk, LineKind};
use crate::{CoreError, ErrorKind, Result};

/// Chosen lines of one hunk: indexes into [`Hunk::lines`]. Only added and removed lines
/// can be chosen.
#[derive(Deserialize, specta::Type, Clone, PartialEq, Debug)]
pub struct LineSelection {
    pub hunk: u32,
    pub lines: Vec<u32>,
}

/// The mode of a file the patch creates, unless the caller knows better.
const REGULAR_FILE: &str = "100644";

/// The patch, for `git apply --cached` (`reverse` false: `diff` is index to working tree)
/// or `git apply --cached --reverse` (`reverse` true: `diff` is HEAD to index), that applies
/// only the chosen lines.
///
/// Within a chosen hunk, a line that is not chosen keeps the content the index has: when
/// staging, an unchosen added line is left out and an unchosen removed line becomes
/// context; when unstaging, the other way round. Hunk headers are recomputed.
///
/// Refused, with no patch: a truncated diff, a body that is not text, a conflicted, renamed
/// or type-changed file, a hunk or line index that does not exist, a context line, and an
/// empty selection.
pub fn build(diff: &FileDiff, selection: &[LineSelection], reverse: bool) -> Result<String> {
    build_with_mode(diff, selection, reverse, REGULAR_FILE)
}

/// [`build`], creating a new file with `new_file_mode` (`100644` or `100755`).
pub(crate) fn build_with_mode(
    diff: &FileDiff,
    selection: &[LineSelection],
    reverse: bool,
    new_file_mode: &str,
) -> Result<String> {
    let chosen = choose(diff, selection)?;
    let name = |prefix: &str| quote(&format!("{prefix}{}", diff.path));
    let creates = !reverse && matches!(diff.kind, ChangeKind::Untracked | ChangeKind::Added);
    let mut out = format!("diff --git {} {}\n", name("a/"), name("b/"));
    if creates {
        out.push_str(&format!("new file mode {new_file_mode}\n--- /dev/null\n"));
    } else {
        out.push_str(&format!("--- {}\n", name("a/")));
    }
    out.push_str(&format!("+++ {}\n", name("b/")));

    // How far the new side has moved from the old side, over the hunks written so far.
    let mut shift: i64 = 0;
    for (hunk, picked) in chosen {
        let mut body = String::new();
        let (mut old_count, mut new_count) = (0i64, 0i64);
        for (i, line) in hunk.lines.iter().enumerate() {
            let Some(sign) = emitted(line.kind, picked.contains(&i), reverse) else {
                continue;
            };
            old_count += i64::from(sign != '+');
            new_count += i64::from(sign != '-');
            body.push(sign);
            body.push_str(&line.text);
            body.push_str(ending(line, diff.crlf));
            if line.no_newline {
                body.push_str("\n\\ No newline at end of file\n");
            }
        }
        // The side the patch is applied to keeps its numbers; the other follows.
        let (old_pos, new_pos) = if reverse {
            let new_pos = position(hunk.new_start, hunk.new_lines);
            (new_pos - shift, new_pos)
        } else {
            let old_pos = position(hunk.old_start, hunk.old_lines);
            (old_pos, old_pos + shift)
        };
        shift += new_count - old_count;
        out.push_str(&format!(
            "@@ -{},{old_count} +{},{new_count} @@\n{body}",
            header_start(old_pos, old_count),
            header_start(new_pos, new_count),
        ));
    }
    Ok(out)
}

/// Checks that every line the patch for `selection` writes is byte for byte the line the
/// file holds: `old` and `new` are the two sides `diff` compared. A line decoded lossily,
/// cut short, or with a line ending other than the one `diff.crlf` gives all lines fails.
pub(crate) fn prove_exact(
    diff: &FileDiff,
    selection: &[LineSelection],
    reverse: bool,
    old: &[u8],
    new: &[u8],
) -> Result<()> {
    let (old_lines, new_lines) = (split_lines(old), split_lines(new));
    for (hunk, picked) in choose(diff, selection)? {
        for (i, line) in hunk.lines.iter().enumerate() {
            if emitted(line.kind, picked.contains(&i), reverse).is_none() {
                continue;
            }
            let actual = match (line.kind, line.old_no, line.new_no) {
                (LineKind::Add, _, Some(n)) => new_lines.get(n as usize - 1),
                (_, Some(n), _) => old_lines.get(n as usize - 1),
                _ => None,
            };
            let mut expected = line.text.clone().into_bytes();
            expected.extend_from_slice(ending(line, diff.crlf).as_bytes());
            if actual != Some(&expected.as_slice()) {
                return Err(not_exact(&diff.path, None));
            }
        }
    }
    Ok(())
}

/// The error for lines that cannot be written back exactly; `detail` is Git's reason.
pub(crate) fn not_exact(path: &str, detail: Option<String>) -> CoreError {
    CoreError {
        kind: ErrorKind::GitFailed,
        message: format!(
            "The selected lines of {path:?} could not be staged individually (its line \
             endings or characters cannot be reproduced exactly); stage the whole file instead."
        ),
        detail,
    }
}

/// The chosen hunks in order, each with its chosen line indexes, after every check.
fn choose<'a>(
    diff: &'a FileDiff,
    selection: &[LineSelection],
) -> Result<Vec<(&'a Hunk, BTreeSet<usize>)>> {
    let path = &diff.path;
    let refuse = |message: String| Err(CoreError::new(ErrorKind::Internal, message));
    match diff.kind {
        ChangeKind::Conflicted => {
            return refuse(format!(
                "{path:?} has unresolved conflicts; resolve them before staging lines."
            ));
        }
        ChangeKind::Renamed | ChangeKind::TypeChanged => {
            return refuse(format!(
                "{path:?} changed name or type; stage the whole file instead."
            ));
        }
        _ => {}
    }
    let hunks = match &diff.body {
        DiffBody::Text(hunks) if !diff.truncated => hunks,
        DiffBody::Text(_) | DiffBody::TooLarge { .. } => {
            return refuse(format!(
                "The diff of {path:?} is too large to stage line by line; stage the whole file instead."
            ));
        }
        DiffBody::Binary => {
            return refuse(format!(
                "{path:?} is a binary file; stage the whole file instead."
            ));
        }
    };
    let mut chosen: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for pick in selection {
        let Some(hunk) = hunks.get(pick.hunk as usize) else {
            return refuse(format!(
                "There is no hunk {} in the diff of {path:?}; refresh and select again.",
                pick.hunk
            ));
        };
        for &index in &pick.lines {
            match hunk.lines.get(index as usize).map(|l| l.kind) {
                None => {
                    return refuse(format!(
                        "Hunk {} of {path:?} has no line {index}; refresh and select again.",
                        pick.hunk
                    ));
                }
                Some(LineKind::Context) => {
                    return refuse(format!(
                        "Line {index} of hunk {} of {path:?} is unchanged; only added or \
                         removed lines can be staged.",
                        pick.hunk
                    ));
                }
                Some(_) => {
                    chosen
                        .entry(pick.hunk as usize)
                        .or_default()
                        .insert(index as usize);
                }
            }
        }
    }
    if chosen.is_empty() {
        return refuse(format!("No lines of {path:?} were selected."));
    }
    Ok(chosen
        .into_iter()
        .map(|(h, lines)| (&hunks[h], lines))
        .collect())
}

/// How a line appears in the patch, or `None` when it is left out.
fn emitted(kind: LineKind, chosen: bool, reverse: bool) -> Option<char> {
    match (kind, chosen, reverse) {
        (LineKind::Context, _, _) => Some(' '),
        (LineKind::Del, true, _) => Some('-'),
        (LineKind::Add, true, _) => Some('+'),
        // Not chosen: the line stays as the index has it.
        (LineKind::Del, false, false) | (LineKind::Add, false, true) => Some(' '),
        (LineKind::Add, false, false) | (LineKind::Del, false, true) => None,
    }
}

fn ending(line: &DiffLine, crlf: bool) -> &'static str {
    match (line.no_newline, crlf) {
        (true, _) => "",
        (false, true) => "\r\n",
        (false, false) => "\n",
    }
}

/// The 0-based position before a hunk side's first line, from its header numbers: a side
/// with no lines names the line it follows.
fn position(start: u32, count: u32) -> i64 {
    i64::from(start) - i64::from(count > 0)
}

fn header_start(position: i64, count: i64) -> i64 {
    position + i64::from(count > 0)
}

/// The file's lines, each with its line ending; the last one may have none.
fn split_lines(data: &[u8]) -> Vec<&[u8]> {
    data.split_inclusive(|&b| b == b'\n').collect()
}

/// A path as Git writes it in a patch header, always quoted: `"`, `\`, control characters
/// and every byte outside ASCII are escaped as Git's C-style quoting does.
fn quote(name: &str) -> String {
    let mut out = String::from("\"");
    for &b in name.as_bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(char::from(b)),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out.push('"');
    out
}

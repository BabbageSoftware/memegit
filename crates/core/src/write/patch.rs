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
    /// The hunk's index in the diff's hunks; one that does not exist is refused.
    pub hunk: u32,
    /// Indexes into that hunk's lines; an index that does not exist, or a context line,
    /// is refused.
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
///
/// A line with no newline after it may only be the last line of its side. When lines the
/// patch keeps follow such a line on one side, that side gets the line with a newline
/// (CRLF in a CRLF file): a kept, unterminated last line is written as removed, then added
/// back with its newline, so the lines after it start on a line of their own.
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

    // Every line the patch writes, in order, with its hunk's position in `chosen`.
    let written: Vec<(usize, char, &DiffLine)> = chosen
        .iter()
        .enumerate()
        .flat_map(|(h, (hunk, picked))| {
            hunk.lines.iter().enumerate().filter_map(move |(i, line)| {
                emitted(line.kind, picked.contains(&i), reverse).map(|sign| (h, sign, line))
            })
        })
        .collect();
    // Whether a line written later is on the old side, and on the new side.
    let mut later = vec![(false, false); written.len()];
    let (mut old_after, mut new_after) = (false, false);
    for (k, &(_, sign, _)) in written.iter().enumerate().rev() {
        later[k] = (old_after, new_after);
        old_after |= sign != '+';
        new_after |= sign != '-';
    }
    let newline = terminator(diff.crlf);

    // How far the new side has moved from the old side, over the hunks written so far.
    let mut shift: i64 = 0;
    let mut next = 0;
    for (h, (hunk, _)) in chosen.iter().enumerate() {
        let mut body = String::new();
        let (mut old_count, mut new_count) = (0i64, 0i64);
        while let Some(&(_, sign, line)) = written.get(next).filter(|w| w.0 == h) {
            let (old_later, new_later) = later[next];
            next += 1;
            old_count += i64::from(sign != '+');
            new_count += i64::from(sign != '-');
            if !line.no_newline {
                body.push(sign);
                body.push_str(&line.text);
                body.push_str(newline);
                continue;
            }
            let mut push = |sign: char, last: bool| {
                body.push(sign);
                body.push_str(&line.text);
                body.push_str(if last {
                    "\n\\ No newline at end of file\n"
                } else {
                    newline
                });
            };
            match sign {
                '-' => push('-', !old_later),
                '+' => push('+', !new_later),
                _ if old_later == new_later => push(' ', !old_later),
                _ => {
                    push('-', !old_later);
                    push('+', !new_later);
                }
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

/// Whether `selection` chooses every added and removed line of every hunk of `diff`. A
/// selection [`build`] refuses is never every change.
pub(crate) fn selects_every_change(diff: &FileDiff, selection: &[LineSelection]) -> bool {
    let (Ok(chosen), DiffBody::Text(hunks)) = (choose(diff, selection), &diff.body) else {
        return false;
    };
    chosen.len() == hunks.len()
        && chosen.iter().all(|(hunk, picked)| {
            hunk.lines
                .iter()
                .enumerate()
                .all(|(i, line)| line.kind == LineKind::Context || picked.contains(&i))
        })
}

/// Proves `patch` (from [`build_with_mode`]) exact before Git sees it, and returns the
/// bytes the index entry must hold once it is applied.
///
/// The expected bytes come from the two sides `diff` compared (`old`, `new`) and the
/// selection alone, never from the patch text: the side the index holds now, with chosen
/// lines removed and inserted, every line keeping its own bytes and ending. A line with no
/// newline that is no longer last gets one (CRLF in a CRLF file). The patch is then applied
/// here to that side, strictly (at its stated lines only, no searching, no fuzz); unless
/// the result is the expected bytes, nothing may run.
pub(crate) fn prove(
    diff: &FileDiff,
    selection: &[LineSelection],
    reverse: bool,
    patch: &str,
    old: &[u8],
    new: &[u8],
) -> Result<Vec<u8>> {
    let expected = expected(diff, selection, reverse, old, new)?;
    let base = if reverse { new } else { old };
    match apply_strict(patch, base, reverse) {
        Some(result) if result == expected => Ok(expected),
        _ => Err(not_exact(&diff.path, None)),
    }
}

/// What the index entry holds after the chosen lines are applied, from the raw sides.
fn expected(
    diff: &FileDiff,
    selection: &[LineSelection],
    reverse: bool,
    old: &[u8],
    new: &[u8],
) -> Result<Vec<u8>> {
    let (old_lines, new_lines) = (split_lines(old), split_lines(new));
    // The index holds `base`; chosen lines of `other` are inserted into it.
    let (base, other) = if reverse {
        (&new_lines, &old_lines)
    } else {
        (&old_lines, &new_lines)
    };
    let missing = || not_exact(&diff.path, None);
    let mut out: Vec<&[u8]> = Vec::new();
    let mut next = 0;
    for (hunk, picked) in choose(diff, selection)? {
        for (i, line) in hunk.lines.iter().enumerate() {
            let (base_no, other_no) = if reverse {
                (line.new_no, line.old_no)
            } else {
                (line.old_no, line.new_no)
            };
            let chosen = picked.contains(&i);
            if let Some(n) = base_no {
                let n = n as usize;
                if n == 0 || n <= next || n > base.len() {
                    return Err(missing());
                }
                out.extend(&base[next..n - 1]);
                if line.kind == LineKind::Context || !chosen {
                    out.push(base[n - 1]);
                }
                next = n;
            } else if chosen {
                let n = other_no.ok_or_else(missing)? as usize;
                out.push(other.get(n.wrapping_sub(1)).ok_or_else(missing)?);
            }
        }
    }
    out.extend(&base[next..]);
    let newline = terminator(diff.crlf).as_bytes();
    let mut bytes = Vec::new();
    let last = out.len().saturating_sub(1);
    for (k, line) in out.iter().enumerate() {
        bytes.extend_from_slice(line);
        if k < last && !line.ends_with(b"\n") {
            bytes.extend_from_slice(newline);
        }
    }
    Ok(bytes)
}

/// Applies a single-file unified diff to `base` (in reverse when `reverse`), matching each
/// hunk only at the line its header states. `None` when any hunk does not match exactly or
/// the patch is malformed.
fn apply_strict(patch: &str, base: &[u8], reverse: bool) -> Option<Vec<u8>> {
    let base = split_lines(base);
    let lines = split_lines(patch.as_bytes());
    let mut at = lines.iter().position(|l| l.starts_with(b"@@ "))?;
    let mut out: Vec<u8> = Vec::new();
    let mut next = 0;
    while at < lines.len() {
        let (old_start, old_count, new_start, new_count) = hunk_header(lines[at])?;
        at += 1;
        let (mut old_side, mut new_side) = (Vec::new(), Vec::new());
        while at < lines.len() && !lines[at].starts_with(b"@@ ") {
            let (&sign, rest) = lines[at].split_first()?;
            let mut text = rest.to_vec();
            if lines.get(at + 1).is_some_and(|l| l.starts_with(b"\\")) {
                // "\ No newline at end of file": the line before has no newline.
                text.pop().filter(|&b| b == b'\n')?;
                at += 1;
            }
            match sign {
                b' ' => {
                    old_side.push(text.clone());
                    new_side.push(text);
                }
                b'-' => old_side.push(text),
                b'+' => new_side.push(text),
                _ => return None,
            }
            at += 1;
        }
        if old_side.len() != old_count || new_side.len() != new_count {
            return None;
        }
        let (from, start, to) = if reverse {
            (new_side, new_start, old_side)
        } else {
            (old_side, old_start, new_side)
        };
        let pos = start.checked_sub(usize::from(!from.is_empty()))?;
        if pos < next || pos + from.len() > base.len() {
            return None;
        }
        out.extend(base[next..pos].iter().flat_map(|l| l.iter()));
        if base[pos..pos + from.len()]
            .iter()
            .zip(&from)
            .any(|(have, want)| *have != want.as_slice())
        {
            return None;
        }
        out.extend(to.iter().flatten());
        next = pos + from.len();
    }
    out.extend(base[next..].iter().flat_map(|l| l.iter()));
    Some(out)
}

/// `@@ -a,b +c,d @@` as `(a, b, c, d)`.
fn hunk_header(line: &[u8]) -> Option<(usize, usize, usize, usize)> {
    let text = std::str::from_utf8(line).ok()?;
    let inner = text.strip_prefix("@@ -")?.split(" @@").next()?;
    let (old, new) = inner.split_once(" +")?;
    let pair = |s: &str| -> Option<(usize, usize)> {
        let (start, count) = s.split_once(',')?;
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let ((a, b), (c, d)) = (pair(old)?, pair(new)?);
    Some((a, b, c, d))
}

/// The line ending the patch and the expected bytes give a line that gains one: CRLF in a
/// file whose diff says it uses CRLF, else LF.
fn terminator(crlf: bool) -> &'static str {
    if crlf { "\r\n" } else { "\n" }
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
        log_entry: None,
        access: None,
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

/// The 0-based position before a hunk side's first line, from its header numbers: a side
/// with no lines names the line it follows.
fn position(start: u32, count: u32) -> i64 {
    i64::from(start) - i64::from(count > 0)
}

/// The start number a hunk header writes for a side at 0-based `position` with `count`
/// lines: the inverse of `position`.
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

//! Patterns on a priority list, and what a list stands for.
//!
//! An entry of the list is a branch name or a pattern: an entry with `*` or `?` in it. No
//! branch name can hold either, so the two never mix and a list saved before patterns
//! existed means what it meant. `*` matches any run of characters (`/` and the empty run
//! included), `?` exactly one Unicode scalar value; nothing else is special. A pattern is
//! matched against the whole short name of a local branch, case and all.
//!
//! [`expand`] turns a list into the branches it stands for, in order. The interface does
//! the same in `src/features/priority/priority.ts`; both are held to one table of cases,
//! `crates/core/tests/data/priority-glob.json`.
//!
//! A pattern is only ever validated and compared: it is never handed to Git, made into a
//! path or a regular expression, or logged.

use crate::repo::is_branch_name;

/// The most branches an expanded list holds: the lanes the graph keeps for them.
pub const MOST: usize = 16;
/// The most bytes a pattern holds.
pub const MAX_PATTERN_BYTES: usize = 255;
/// The most wildcards a pattern holds, so matching it stays cheap.
pub const MAX_WILDCARDS: usize = 8;

/// Whether list entry `entry` is a pattern (holds `*` or `?`) and not a branch name.
pub fn is_pattern(entry: &str) -> bool {
    entry.bytes().any(|b| b == b'*' || b == b'?')
}

/// Whether `pattern` matches the whole of `name`.
///
/// Iterative: on a mismatch it goes back only to the last `*`, which then takes one more
/// character. The worst case is about the pattern's length times the name's (a long
/// literal after a `*` against a long name of near misses); patterns are held to 255 bytes
/// and 8 wildcards, and `*a*a*a*a*a*a*a*b` against 200 `a`s takes a few thousand steps.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.as_bytes(), name);
    let (mut pi, mut ni) = (0, 0);
    // The last `*` seen: the place after it in the pattern, and where its run ends in the name.
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        // `ni` is always on a character boundary of `name`.
        let c = n[ni..].chars().next().unwrap_or_default();
        match p.get(pi) {
            Some(b'*') => {
                pi += 1;
                star = Some((pi, ni));
                continue;
            }
            Some(b'?') => {
                pi += 1;
                ni += c.len_utf8();
                continue;
            }
            Some(_) => {
                // `pi` is on a character boundary too: wildcards are one byte each.
                let want = pattern[pi..].chars().next().unwrap_or_default();
                if want == c {
                    pi += want.len_utf8();
                    ni += c.len_utf8();
                    continue;
                }
            }
            None => {}
        }
        let Some((after, run_end)) = star else {
            return false;
        };
        let taken = n[run_end..].chars().next().map_or(1, char::len_utf8);
        star = Some((after, run_end + taken));
        pi = after;
        ni = run_end + taken;
    }
    p[pi..].iter().all(|&b| b == b'*')
}

/// The branches list `entries` stands for, most significant first, at most [`MOST`].
///
/// `locals` are the existing local branches' short names in the order the Local list sorts
/// them: byte order of the name, as the reference store yields them. An entry that is a
/// name stands for that branch when it exists. A pattern stands for every branch it
/// matches that no name on the list names and no earlier pattern took, in `locals` order.
/// An entry given again, or one that stands for nothing, takes no place.
pub fn expand<E: AsRef<str>, L: AsRef<str>>(entries: &[E], locals: &[L]) -> Vec<String> {
    let exists = |name: &str| locals.iter().any(|l| l.as_ref() == name);
    let named = |name: &str| {
        entries
            .iter()
            .any(|e| e.as_ref() == name && !is_pattern(e.as_ref()))
    };
    let mut out: Vec<String> = Vec::new();
    for entry in entries {
        if out.len() == MOST {
            break;
        }
        let entry = entry.as_ref();
        if !is_pattern(entry) {
            if exists(entry) && !out.iter().any(|n| n == entry) {
                out.push(entry.to_string());
            }
            continue;
        }
        for local in locals {
            if out.len() == MOST {
                break;
            }
            let local = local.as_ref();
            if matches(entry, local) && !named(local) && !out.iter().any(|n| n == local) {
                out.push(local.to_string());
            }
        }
    }
    out
}

/// Whether `entry` can be on a priority list: a branch name, or a pattern
/// [`pattern_refusal`] accepts.
pub fn is_entry(entry: &str) -> bool {
    if is_pattern(entry) {
        pattern_refusal(entry).is_none()
    } else {
        is_branch_name(entry)
    }
}

/// The short names of `repo`'s local branches in the Local list's order (byte order of the
/// name, as the reference store yields them), the same set `read::refs::list` shows: a
/// reference that cannot be read, or that leads to no commit id at all, is left out.
pub fn local_branches(repo: &crate::Repo) -> crate::Result<Vec<String>> {
    let gix = repo.gix_for_read()?;
    let failed =
        |e: &dyn std::fmt::Display| crate::read::read_error("Could not read the branches.", e);
    let platform = gix.references().map_err(|e| failed(&e))?;
    let mut names = Vec::new();
    for mut reference in platform.local_branches().map_err(|e| failed(&e))?.flatten() {
        if reference.target().try_id().is_none() && reference.peel_to_id().is_err() {
            continue;
        }
        names.push(reference.name().shorten().to_string());
    }
    Ok(names)
}

/// Why pattern `pattern` cannot go on a priority list, `None` when it can. The sentences
/// are fixed: they never repeat the text given.
///
/// A pattern holds 1 to [`MAX_PATTERN_BYTES`] bytes, at least one wildcard and at most
/// [`MAX_WILDCARDS`], and with every wildcard replaced by `x` is a branch name.
pub fn pattern_refusal(pattern: &str) -> Option<&'static str> {
    // The length first, so nothing below reads more than 255 bytes of what was sent.
    if pattern.len() > MAX_PATTERN_BYTES {
        return Some("A pattern is at most 255 bytes long.");
    }
    let wildcards = pattern.bytes().filter(|&b| b == b'*' || b == b'?').count();
    if wildcards > MAX_WILDCARDS {
        Some("A pattern takes at most 8 wildcards (* or ?).")
    } else if wildcards == 0 || !is_branch_name(&pattern.replace(['*', '?'], "x")) {
        Some("A pattern has the form of a branch name with * or ? in it, like release/*.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    /// The table both languages are held to.
    #[derive(Deserialize)]
    struct Table {
        /// One pattern against one name.
        #[serde(rename = "match")]
        matching: Vec<MatchCase>,
        /// One list against some branches.
        expand: Vec<ExpandCase>,
    }

    #[derive(Deserialize)]
    struct MatchCase {
        pattern: String,
        name: String,
        matches: bool,
    }

    #[derive(Deserialize)]
    struct ExpandCase {
        entries: Vec<String>,
        locals: Vec<String>,
        expected: Vec<String>,
    }

    fn table() -> Table {
        serde_json::from_str(include_str!("../../tests/data/priority-glob.json")).unwrap()
    }

    #[test]
    fn every_match_case_of_the_shared_table_holds() {
        let t = table();
        assert!(t.matching.len() >= 40);
        for c in &t.matching {
            assert_eq!(
                matches(&c.pattern, &c.name),
                c.matches,
                "{:?} against {:?}",
                c.pattern,
                c.name
            );
        }
    }

    #[test]
    fn every_expansion_case_of_the_shared_table_holds() {
        for c in table().expand {
            assert_eq!(expand(&c.entries, &c.locals), c.expected, "{:?}", c.entries);
        }
    }

    #[test]
    fn a_pathological_pattern_finishes_at_once() {
        let name = "a".repeat(10_000);
        let start = std::time::Instant::now();
        assert!(!matches("*a*a*a*a*a*a*a*b", &name));
        assert!(start.elapsed() < std::time::Duration::from_millis(50));
    }

    #[test]
    fn a_question_mark_is_one_unicode_scalar_value() {
        assert!(matches("?", "é"));
        assert!(matches("?", "😀"));
        assert!(!matches("?", "e\u{301}"));
    }

    #[test]
    fn a_pattern_is_an_entry_with_a_wildcard() {
        assert!(is_pattern("release/*"));
        assert!(is_pattern("v?"));
        assert!(!is_pattern("main"));
        assert!(!is_pattern(""));
    }

    #[test]
    fn an_entry_is_a_branch_name_or_a_pattern_that_is_accepted() {
        for ok in ["main", "release/1.0", "release/*", "v?"] {
            assert!(is_entry(ok), "{ok}");
        }
        for bad in ["", "a..b", "-x", "a..*", "*a*a*a*a*a*a*a*a*a"] {
            assert!(!is_entry(bad), "{bad}");
        }
    }

    #[test]
    fn a_pattern_is_refused_with_a_fixed_sentence() {
        for ok in [
            "release/*",
            "*",
            "?",
            "*/*",
            "feature/??-*",
            "a*b*c*d*e*f*g*h",
        ] {
            assert_eq!(pattern_refusal(ok), None, "{ok}");
        }
        let form =
            Some("A pattern has the form of a branch name with * or ? in it, like release/*.");
        for bad in [
            "main", "", "-*", "a..*", "* x", "*\n", "*.lock", "/*", "*/", "a//*", "*~", "*^", "*:",
            "*\\", "*[", "@{*", "refs/*", "*.", "x/.*",
        ] {
            assert_eq!(pattern_refusal(bad), form, "{bad:?}");
        }
        assert_eq!(
            pattern_refusal("*a*a*a*a*a*a*a*a*"),
            Some("A pattern takes at most 8 wildcards (* or ?).")
        );
        let long = format!("{}*", "a".repeat(255));
        assert_eq!(
            pattern_refusal(&long),
            Some("A pattern is at most 255 bytes long.")
        );
        assert_eq!(pattern_refusal(&long[1..]), None);
    }

    #[test]
    fn expanding_five_thousand_branches_by_sixteen_patterns_is_quick() {
        let locals: Vec<String> = (0..5_000)
            .map(|i| format!("team{}/topic-{i:05}", i % 50))
            .collect();
        // Patterns that match little, so every one goes through every branch.
        let entries: Vec<String> = (0..16).map(|i| format!("team{i}/*-9999?")).collect();
        let start = std::time::Instant::now();
        let out = expand(&entries, &locals);
        let took = start.elapsed();
        eprintln!(
            "expanding 5,000 branches by 16 patterns: {took:?}, {} placed",
            out.len()
        );
        assert!(took < std::time::Duration::from_millis(500));
    }
}

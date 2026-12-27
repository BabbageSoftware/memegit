//! The search of the whole history: every commit of a [`GraphScope`], however far past the
//! graph's commit limit, matched as the graph's own search matches its rows.
//!
//! It walks in-process, in the order the graph's walk takes commits (newest committer time
//! first, a commit's time lowered to its child's when the child is older, the references
//! of [`Tips`] in their order), so a commit's place in this walk is the commit limit a
//! graph needs to load it. Each commit is read once, when it is first reached; only its
//! parents are kept until it is taken, and for a match its summary and author. No Git
//! program runs: the text searched for never reaches a command line, and nothing is
//! logged.
//!
//! A commit matches when its whole message, its author's name or its author's e-mail
//! contains the text, ignoring case and taking the text literally, or when the text is 4
//! to 64 hexadecimal digits that its id starts with. In `Mine` only the person's commits
//! match. Matches come newest first, a page at a time; a later page walks again and skips
//! the matches before it, so it continues exactly after the page before when the
//! references have not moved. A [`CancelToken`] stops a walk at the next commit.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use gix::bstr::ByteSlice;
use gix::hash::ObjectId;
use gix::objs::commit::MessageRef;
use gix::prelude::Find;
use serde::Serialize;

use super::GraphScope;
use super::search::contains;
use super::tips::Tips;
use crate::read::read_error;
use crate::write::CancelToken;
use crate::{CoreError, ErrorKind, Repo, Result};

/// The most matches one page of a history search holds.
pub const HISTORY_PAGE: usize = 500;

/// The longest text a history search takes, in bytes: more is refused.
pub const MAX_HISTORY_QUERY: usize = 1024;

/// One commit a history search found.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct HistoryMatch {
    /// The full id, in hexadecimal.
    pub oid: String,
    /// The message's first paragraph on one line, decoded lossily.
    pub summary: String,
    /// The author's name, decoded lossily.
    pub author: String,
    /// Author time, seconds since the Unix epoch.
    // `i32` only selects the TypeScript type `number`, as for `GraphRow::time`.
    #[specta(type = i32)]
    pub time: i64,
    /// The commit's place in the walk, from 0: a graph of this scope loads it with a
    /// commit limit above this.
    pub position: u32,
}

/// One page of a history search.
#[derive(Clone, PartialEq, Debug)]
pub struct HistoryPage {
    /// The matches after the skipped ones, newest first, at most the page's size.
    pub matches: Vec<HistoryMatch>,
    /// Another match follows the last one: the next page has at least one.
    pub more: bool,
    /// Commits the walk took.
    pub searched: u32,
}

/// What a history search looks for, and in which commits.
#[derive(Clone, Copy, Debug)]
pub struct HistoryQuery<'a> {
    /// The text, taken literally.
    pub text: &'a str,
    /// Which commits are searched: those the graph of this scope would show.
    pub scope: GraphScope,
    /// In `Mine`: the person's e-mail (trimmed and compared ignoring case). With none,
    /// nothing matches in `Mine`.
    pub email: Option<&'a str>,
}

/// The matches `skip` to `skip + max` of `query` in `repo`'s history, newest first, and
/// whether more follow. An empty text matches nothing. A text holding NUL, or longer than
/// [`MAX_HISTORY_QUERY`] bytes, is refused (`Internal`) before anything is read. `Cancelled`
/// once `cancel` fires.
pub fn search_history(
    repo: &Repo,
    query: HistoryQuery<'_>,
    skip: usize,
    max: usize,
    cancel: &CancelToken,
) -> Result<HistoryPage> {
    let matcher = Matcher::new(query)?;
    let mut page = HistoryPage {
        matches: Vec::new(),
        more: false,
        searched: 0,
    };
    if matcher.is_none() {
        return Ok(page);
    }
    let mut matcher = matcher;
    let mut walk = HistoryWalk::start(repo, query.scope, cancel)?;
    let mut found = 0usize;
    while let Some(taken) = walk.next(&mut matcher)? {
        page.searched = walk.taken;
        let Some(hit) = taken.hit else { continue };
        found += 1;
        if found <= skip {
            continue;
        }
        if page.matches.len() == max {
            page.more = true;
            break;
        }
        page.matches.push(hit);
    }
    Ok(page)
}

/// Where a commit is in the walk of a scope: see [`history_position`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HistoryPosition {
    /// Its place, from 0: a graph of this scope loads it with a commit limit above this.
    At(u32),
    /// The walk took its first `max` commits without reaching it, and goes on: it may be
    /// older still.
    PastMax,
    /// The walk ended without it: it is not in the scope's history (its branch was deleted,
    /// or it is on another branch).
    NotInHistory,
}

/// Commit `oid`'s place in the walk of `scope` in `repo` (see [`HistoryMatch::position`]),
/// looking at most at the first `max` commits. `oid` must be a full id in hexadecimal
/// (`Internal` otherwise, without the text given). `Io` when the walk meets a commit missing
/// from the repository before it: the graph's walk ends there, so no limit loads the commit.
/// `Cancelled` once `cancel` fires.
pub fn history_position(
    repo: &Repo,
    scope: GraphScope,
    oid: &str,
    max: usize,
    cancel: &CancelToken,
) -> Result<HistoryPosition> {
    let id = crate::read::commits::parse_oid(oid)
        .map_err(|_| CoreError::new(ErrorKind::Internal, "The commit id is not valid."))?;
    let mut walk = HistoryWalk::start(repo, scope, cancel)?;
    let mut nothing: Option<Matcher> = None;
    while (walk.taken as usize) < max {
        let Some(taken) = walk.next(&mut nothing)? else {
            return Ok(HistoryPosition::NotInHistory);
        };
        if taken.oid == id {
            return Ok(HistoryPosition::At(walk.taken - 1));
        }
        if let Some(missing) = walk.broken {
            return Err(CoreError::new(
                ErrorKind::Io,
                format!(
                    "Commit {missing} is missing from the repository, so the graph cannot load \
                     the commits past it."
                ),
            ));
        }
    }
    Ok(HistoryPosition::PastMax)
}

/// What decides whether a commit matches.
struct Matcher {
    /// The text, lowercased.
    needle: String,
    /// The text as hexadecimal digits (one per byte) when it is 4 to 64 of them.
    prefix: Option<Vec<u8>>,
    /// Only in `Mine`: the person's e-mail, trimmed and lowercased; `Some("")` matches
    /// nobody.
    email: Option<String>,
    /// Scratch for an ASCII text lowercased.
    lowered: Vec<u8>,
}

impl Matcher {
    /// The matcher for `query`: `None` for an empty text, refused for one holding NUL or
    /// too long.
    fn new(query: HistoryQuery<'_>) -> Result<Option<Matcher>> {
        if query.text.contains('\0') {
            return Err(CoreError::new(
                ErrorKind::SearchTextRefused,
                "The search text holds a NUL character.",
            ));
        }
        if query.text.len() > MAX_HISTORY_QUERY {
            return Err(CoreError::new(
                ErrorKind::SearchTextRefused,
                format!(
                    "Search all history takes at most {} bytes of text.",
                    grouped(MAX_HISTORY_QUERY)
                ),
            ));
        }
        if query.text.is_empty() {
            return Ok(None);
        }
        let email = (query.scope == GraphScope::Mine).then(|| {
            query
                .email
                .map(|e| e.trim().to_lowercase())
                .unwrap_or_default()
        });
        Ok(Some(Matcher {
            needle: query.text.to_lowercase(),
            prefix: hex_prefix(query.text),
            email,
            lowered: Vec::new(),
        }))
    }

    /// Whether the commit `id` with `commit`'s author and message matches.
    fn matches(&mut self, id: &ObjectId, commit: &gix::objs::CommitRef<'_>) -> bool {
        let (name, email) = match commit.author() {
            Ok(a) => (a.name, a.email),
            Err(_) => ("".into(), "".into()),
        };
        if let Some(mine) = &self.email
            && (mine.is_empty() || email.to_str_lossy().trim().to_lowercase() != *mine)
        {
            return false;
        }
        let needle = self.needle.as_str();
        self.prefix
            .as_ref()
            .is_some_and(|p| starts_with(id.as_bytes(), p))
            || contains(name, needle, &mut self.lowered)
            || contains(email, needle, &mut self.lowered)
            || contains(commit.message, needle, &mut self.lowered)
    }
}

/// `n` with a comma between each group of three digits, as the interface writes numbers in
/// English (`1,024`).
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `text` as hexadecimal digits, if it is 4 to 64 of them.
fn hex_prefix(text: &str) -> Option<Vec<u8>> {
    (4..=64).contains(&text.len()).then_some(())?;
    text.bytes()
        .map(|b| (b as char).to_digit(16).map(|d| d as u8))
        .collect()
}

/// Whether the id `bytes` starts with the hexadecimal `digits`; never when there are more
/// digits than the id has.
fn starts_with(bytes: &[u8], digits: &[u8]) -> bool {
    digits.len() <= bytes.len() * 2
        && digits.iter().enumerate().all(|(i, &d)| {
            let byte = bytes[i / 2];
            let nibble = if i % 2 == 0 { byte >> 4 } else { byte & 0xf };
            nibble == d
        })
}

/// A commit reached and not yet taken.
struct Pending {
    /// Its id.
    oid: ObjectId,
    /// Its parents, none at a shallow clone's boundary.
    parents: Vec<ObjectId>,
    /// What a search shows of it, when it matched.
    hit: Option<HistoryMatch>,
}

/// One commit the walk took.
struct Taken {
    /// Its id.
    oid: ObjectId,
    /// What a search shows of it, when it matched; its `position` is set.
    hit: Option<HistoryMatch>,
}

/// One walk of a scope's history, in the graph's order.
struct HistoryWalk<'a> {
    /// A handle of the walk's own.
    gix: gix::Repository,
    /// Stops the walk.
    cancel: &'a CancelToken,
    /// The commits at a shallow clone's boundary: their parents are never looked up.
    shallow: HashSet<ObjectId>,
    /// Walk node number of every commit reached.
    nodes: gix::hashtable::HashMap<ObjectId, u32>,
    /// Committer time per node, lowered to a child's when the child is older.
    times: Vec<i64>,
    /// Per node: taken from the queue.
    done: Vec<bool>,
    /// The nodes reached and not taken.
    pending: HashMap<u32, Pending>,
    /// Newest time first, then the first reached.
    queue: BinaryHeap<(i64, Reverse<u32>)>,
    /// The starts, reached on the first call of [`HistoryWalk::next`].
    starts: Vec<ObjectId>,
    /// Commits taken.
    taken: u32,
    /// The first parent found missing from the repository: the graph's walk ends at the
    /// commit that names it, and so does this one (its other parents are still walked).
    broken: Option<ObjectId>,
    /// Scratch for an object's bytes.
    buf: Vec<u8>,
}

impl<'a> HistoryWalk<'a> {
    /// A walk of `scope` in `repo` that has read its references and reached nothing yet.
    fn start(repo: &Repo, scope: GraphScope, cancel: &'a CancelToken) -> Result<Self> {
        let gix = repo.gix_for_read()?;
        let starts = Tips::read(&gix, scope, || cancel.is_cancelled())
            .ok_or_else(cancelled)?
            .starts(scope);
        let shallow = match gix.shallow_commits() {
            Ok(Some(commits)) => commits.iter().copied().collect(),
            _ => HashSet::new(),
        };
        Ok(HistoryWalk {
            gix,
            cancel,
            shallow,
            nodes: Default::default(),
            times: Vec::new(),
            done: Vec::new(),
            pending: HashMap::new(),
            queue: BinaryHeap::new(),
            starts,
            taken: 0,
            broken: None,
            buf: Vec::new(),
        })
    }

    /// The next commit, newest first; `None` once every commit is taken. Each commit
    /// reached is matched with `matcher`, when there is one.
    fn next(&mut self, matcher: &mut Option<Matcher>) -> Result<Option<Taken>> {
        for start in std::mem::take(&mut self.starts) {
            self.reach(start, i64::MAX, matcher)?;
        }
        while let Some((time, Reverse(node))) = self.queue.pop() {
            let n = node as usize;
            if self.done[n] || self.times[n] != time {
                continue; // superseded by an entry with a lower time
            }
            if self.cancel.is_cancelled() {
                return Err(cancelled());
            }
            self.done[n] = true;
            let Some(pending) = self.pending.remove(&node) else {
                continue;
            };
            for parent in pending.parents {
                let Some(p) = self.reach(parent, time, matcher)? else {
                    if !self.gix.has_object(parent) {
                        self.broken.get_or_insert(parent);
                    }
                    continue;
                };
                let p = p as usize;
                if !self.done[p] && time < self.times[p] {
                    self.times[p] = time;
                    self.queue.push((time, Reverse(p as u32)));
                }
            }
            let position = self.taken;
            self.taken += 1;
            let hit = pending.hit.map(|hit| HistoryMatch { position, ..hit });
            return Ok(Some(Taken {
                oid: pending.oid,
                hit,
            }));
        }
        Ok(None)
    }

    /// The node of commit `id`, reading, matching and queueing it the first time it is
    /// reached (`bound`: the time of the child it was reached from). `None` for an object
    /// that is missing or not a commit: the walk goes on without it.
    fn reach(
        &mut self,
        id: ObjectId,
        bound: i64,
        matcher: &mut Option<Matcher>,
    ) -> Result<Option<u32>> {
        if let Some(&node) = self.nodes.get(&id) {
            return Ok(Some(node));
        }
        let failed = |e: gix::Error| read_error(format!("Commit {id} could not be read."), e);
        let Some(data) = self
            .gix
            .objects
            .try_find(&id, &mut self.buf)
            .map_err(failed)?
        else {
            return Ok(None);
        };
        if data.kind != gix::objs::Kind::Commit {
            return Ok(None);
        }
        let commit = gix::objs::CommitRef::from_bytes(data.data, data.object_hash)
            .map_err(|e| read_error(format!("Commit {id} could not be read."), e))?;
        let committed = commit.committer().map_or(0, |c| c.seconds());
        let matched = matcher.as_mut().is_some_and(|m| m.matches(&id, &commit));
        let hit = match matched {
            true => Some(HistoryMatch {
                oid: id.to_string(),
                summary: MessageRef::from_bytes(commit.message)
                    .summary()
                    .to_str_lossy()
                    .into_owned(),
                author: commit
                    .author()
                    .map(|a| a.name.to_str_lossy().into_owned())
                    .unwrap_or_default(),
                time: commit.author().map_or(committed, |a| a.seconds()),
                position: 0,
            }),
            false => None,
        };
        let parents = if self.shallow.contains(&id) {
            Vec::new()
        } else {
            commit.parents().collect()
        };
        let node = self.times.len() as u32;
        let time = committed.min(bound);
        self.nodes.insert(id, node);
        self.times.push(time);
        self.done.push(false);
        self.pending.insert(
            node,
            Pending {
                oid: id,
                parents,
                hit,
            },
        );
        self.queue.push((time, Reverse(node)));
        Ok(Some(node))
    }
}

/// The error a cancelled history walk ends with.
fn cancelled() -> CoreError {
    CoreError::new(ErrorKind::Cancelled, "The search was cancelled.")
}

//! Which commit is on which priority line.
//!
//! Each priority branch that exists has a line: the commits reached from its start by
//! following first parents. The start is the branch's tip, or its upstream's tip when the
//! upstream is ahead and the branch has nothing of its own (told by reading at most
//! [`UPSTREAM_READS`] commits; past that, the tip). Line `i` is the `i`-th such
//! branch in list order, and a commit on several lines belongs to the first.
//!
//! [`Lines`] learns this while the walk goes, without a pass of its own over history:
//! every start is claimed before the walk begins, and a placed commit on a line hands its
//! line on to its first parent (the lower line wins when two hand on to one commit). A
//! start the walk does not begin from (in `CurrentBranch`, a branch the checked-out one
//! only passes) gets a cursor that follows first parents just ahead of the walk, by
//! committer time, claiming the commits it passes. It skips a walk node already placed
//! and goes on below it. It ends when it meets a walk node not placed yet (placing that
//! node hands the line on), a commit claimed by a more significant line, a commit with no
//! parent, a commit it cannot read, or the commit limit of first-parent steps. A commit no
//! line reaches within those limits is an ordinary commit.
//!
//! The cursor waits for the walk at each commit's own committer time. When first-parent
//! times are out of order, the walk can place a line commit while the cursor waits above
//! it at an older-dated one: that commit is then ordinary in the streaming walk, and the
//! line goes on below it. The exact walk moves every cursor to its end before it places a
//! row, so there the same commit is on its line. The streaming walk does not need the
//! exact one for this (its own commits are in order), so the streaming rows are the ones
//! shown.
//!
//! With no priority branch nothing here does any work.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use gix::hash::ObjectId;
use gix::prelude::Find;
use gix::revwalk::graph::Commit;

use crate::read::refs::{self, WalkLimits};

/// No line: the commit is ordinary.
const NONE: u8 = u8::MAX;
/// Names on a list at most; the names after them are ignored.
const MOST: usize = super::priority_glob::MOST;
/// Commits the comparison of a branch with its upstream reads at most. It runs before the
/// first row, so it is kept far below the commit limit: about 3 ms on the bench fixture.
/// An upstream further ahead than that leaves the line at the branch's tip.
const UPSTREAM_READS: usize = 1_000;
/// The exact walk's first-parent row for a row whose first parent has no row.
const NO_ROW: u32 = u32::MAX;

/// A line followed ahead of the walk, from a start the walk does not begin from.
struct Cursor {
    /// The number of the line it follows: its place among the lines (the existing priority
    /// branches, most significant first).
    line: u8,
    /// The next commit to claim.
    at: ObjectId,
    /// Its committer time.
    time: i64,
    /// Its first parent, if it has one.
    first: Option<ObjectId>,
    /// First-parent steps from the start to `at`.
    hops: usize,
}

/// The priority lines of one walk, and which walk node is on which.
#[derive(Default)]
pub(super) struct Lines {
    /// One per priority branch that exists, in list order: where its line starts.
    starts: Vec<ObjectId>,
    /// Commits a line claims before the walk has reached them: the line's number.
    claims: HashMap<ObjectId, u8>,
    /// Per walk node (per row once [`Lines::renumber`] ran): its line, or [`NONE`].
    owner: Vec<u8>,
    /// After [`Lines::renumber`]: per row, the row of its first parent, or [`NO_ROW`].
    first: Vec<u32>,
    /// One per start the walk does not begin from, until it ends.
    cursors: Vec<Cursor>,
    /// Commits a cursor may claim.
    limit: usize,
    /// Scratch for reading a commit's object, reused for every read.
    buf: Vec<u8>,
}

impl Lines {
    /// The lines of `names` (local branch short names, most significant first) in `gix`.
    /// `branch` gives a local branch's full reference name and commit, `None` when there
    /// is no such branch; a name with no branch, one already given or one past the 16th
    /// takes no line.
    /// Comparing a branch with its upstream reads at most `limit` commits, and never more
    /// than [`UPSTREAM_READS`].
    pub fn new(
        gix: &gix::Repository,
        names: &[String],
        branch: impl Fn(&str) -> Option<(gix::refs::FullName, ObjectId)>,
        limit: usize,
    ) -> Lines {
        let mut lines = Lines {
            limit,
            ..Lines::default()
        };
        // One commit cache for every comparison: a commit two of them read is read once.
        let cache = gix.commit_graph_if_enabled().ok().flatten();
        let mut graph = None;
        for (i, name) in names.iter().enumerate().take(MOST) {
            if names[..i].contains(name) {
                continue;
            }
            let Some((full, tip)) = branch(name) else {
                continue;
            };
            let start = match super::store::upstream_of(gix, full.as_ref()) {
                Some(upstream)
                    if upstream != tip
                        && only_behind(
                            graph.get_or_insert_with(|| gix.revision_graph(cache.as_ref())),
                            tip,
                            upstream,
                            limit.min(UPSTREAM_READS),
                        ) =>
                {
                    upstream
                }
                _ => tip,
            };
            let line = lines.starts.len() as u8;
            lines.starts.push(start);
            lines.claims.entry(start).or_insert(line);
        }
        lines
    }

    /// Priority lines: the lanes to keep.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// Records walk node `id`, just made (nodes are numbered in the order made).
    pub fn reached(&mut self, id: &ObjectId) {
        if self.starts.is_empty() {
            return;
        }
        self.owner
            .push(self.claims.get(id).copied().unwrap_or(NONE));
    }

    /// Gives a cursor to every line whose start is not a walk node (`is_node` says) and
    /// is its own (not claimed by a more significant line), reading the start.
    pub fn begin(&mut self, gix: &gix::Repository, is_node: impl Fn(&ObjectId) -> bool) {
        for (line, &start) in self.starts.iter().enumerate() {
            let line = line as u8;
            if is_node(&start) || self.claims.get(&start) != Some(&line) {
                continue;
            }
            if let Some((time, first)) = read(gix, &mut self.buf, start) {
                self.cursors.push(Cursor {
                    line,
                    at: start,
                    time,
                    first,
                    hops: 0,
                });
            }
        }
    }

    /// Moves every cursor on past the commits with a committer time of at least `until`.
    /// `node` gives the walk node of a commit, if it is one, and whether it is placed.
    pub fn advance(
        &mut self,
        until: i64,
        gix: &gix::Repository,
        node: impl Fn(&ObjectId) -> Option<(u32, bool)>,
    ) {
        let mut i = 0;
        while i < self.cursors.len() {
            if self.step(i, until, gix, &node) {
                self.cursors.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// Moves cursor `i` on as [`Lines::advance`] says; `true` when it has ended.
    fn step(
        &mut self,
        i: usize,
        until: i64,
        gix: &gix::Repository,
        node: &impl Fn(&ObjectId) -> Option<(u32, bool)>,
    ) -> bool {
        let cursor = &mut self.cursors[i];
        loop {
            if cursor.hops >= self.limit {
                return true;
            }
            match node(&cursor.at) {
                // The walk has it: placing it hands the line on to its first parent.
                Some((n, false)) => {
                    let owner = &mut self.owner[n as usize];
                    *owner = (*owner).min(cursor.line);
                    return true;
                }
                // Placed already (commit times out of order): too late for its row.
                Some((_, true)) => {}
                None => {
                    if cursor.time < until {
                        return false;
                    }
                    match self.claims.entry(cursor.at) {
                        Entry::Occupied(claim) if *claim.get() < cursor.line => return true,
                        Entry::Occupied(mut claim) => {
                            claim.insert(cursor.line);
                        }
                        Entry::Vacant(claim) => {
                            claim.insert(cursor.line);
                        }
                    }
                }
            }
            let Some(next) = cursor.first else {
                return true;
            };
            let Some((time, first)) = read(gix, &mut self.buf, next) else {
                return true;
            };
            cursor.at = next;
            cursor.time = time;
            cursor.first = first;
            cursor.hops += 1;
        }
    }

    /// The line of walk node `node`, about to be placed, handing it on to `first_parent`
    /// (its first parent's walk node) when it has one. `None`: an ordinary commit.
    pub fn line(&mut self, node: u32, first_parent: Option<u32>) -> Option<u16> {
        let own = *self.owner.get(node as usize)?;
        if own == NONE {
            return None;
        }
        if let Some(parent) = first_parent.and_then(|p| self.owner.get_mut(p as usize)) {
            *parent = (*parent).min(own);
        }
        Some(u16::from(own))
    }

    /// For the exact walk, once every commit is taken: numbers the lines by row instead of
    /// walk node. Row `row` is walk node `taken[row]`; `first_parent` gives the row of a
    /// row's first parent, `None` when that parent has no row.
    pub fn renumber(&mut self, taken: &[u32], first_parent: impl Fn(usize) -> Option<u32>) {
        if self.starts.is_empty() {
            return;
        }
        self.owner = taken.iter().map(|&n| self.owner[n as usize]).collect();
        self.first = (0..taken.len())
            .map(|row| first_parent(row).unwrap_or(NO_ROW))
            .collect();
    }

    /// [`Lines::line`] for row `row` of the exact walk, after [`Lines::renumber`].
    pub fn row_line(&mut self, row: u32) -> Option<u16> {
        let first = self.first.get(row as usize).copied();
        self.line(row, first.filter(|&p| p != NO_ROW))
    }
}

/// Whether `upstream` has commits `tip` lacks and `tip` none that `upstream` lacks,
/// taking at most `limit` commits in `graph` (shared by the comparisons of one walk, so a
/// commit an earlier one read is not read again). `false` when that cannot be told.
fn only_behind(
    graph: &mut gix::revwalk::Graph<'_, '_, Commit<u8>>,
    tip: ObjectId,
    upstream: ObjectId,
    limit: usize,
) -> bool {
    let limits = WalkLimits {
        commits: Some(limit),
        stop_at_missing: true,
    };
    refs::walk(graph, tip, upstream, limits)
        .is_ok_and(|w| !w.gave_up && w.ahead == 0 && w.behind > 0)
}

/// Commit `id`'s committer time and first parent; `None` when it is missing, not a
/// commit or cannot be read.
fn read(gix: &gix::Repository, buf: &mut Vec<u8>, id: ObjectId) -> Option<(i64, Option<ObjectId>)> {
    let data = gix.objects.try_find(&id, buf).ok()??;
    if data.kind != gix::objs::Kind::Commit {
        return None;
    }
    let commit = gix::objs::CommitRef::from_bytes(data.data, data.object_hash).ok()?;
    let time = commit.committer().map_or(0, |c| c.seconds());
    Some((time, commit.parents().next()))
}

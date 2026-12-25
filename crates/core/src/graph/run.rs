//! Which commits a run of the graph takes: several commits along one line, each the first
//! parent of the one above, from an anchor toward a target.
//!
//! The store keeps no parent ids, so a commit's first parent is read from the repository.
//! Every read is bounded by the rows between the run's two ends: a child is always above its
//! parents, so a line between two rows passes only through the rows between them. Those
//! rows are read from the store once per call (their ids, mapped to rows, and their
//! colours), and each of their commits is read from the repository at most once. A target
//! more than [`REACH`] rows from the anchor counts as the row at that distance (the run is
//! not `capped` for that), and a run holds at most [`MAX_RUN`] commits.

use std::collections::HashMap;

use gix::hash::ObjectId;
use serde::{Deserialize, Serialize};

use super::GraphStore;
use super::store::Data;
use crate::read::commits::parse_oid;
use crate::read::read_error;
use crate::{Repo, Result};

/// The most commits a run holds.
pub const MAX_RUN: usize = 200;
/// The most rows a run reaches from its anchor.
pub const REACH: u32 = 5_000;

/// How far a run goes from its anchor.
#[derive(Deserialize, specta::Type, Clone, Debug)]
pub enum RunTo {
    /// As far as this commit's row (a full id).
    Row(String),
    /// One commit above this one (the run's newest, a full id), on its line.
    Newer(String),
    /// One commit below this one (the run's oldest, a full id): its first parent.
    Older(String),
}

/// One commit of a run, as the graph shows it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct RunCommit {
    /// The full 40-character id.
    pub oid: String,
    /// The commit's row in the graph that answered.
    pub row: u32,
    /// The message's first paragraph on one line, decoded lossily.
    pub summary: String,
    /// The author's name.
    pub author: String,
    /// Author time, seconds since the Unix epoch.
    // `i32` only selects the TypeScript type `number`, as for `GraphRow::time`.
    #[specta(type = i32)]
    pub time: i64,
    /// Whether the commit has more than one parent.
    pub is_merge: bool,
}

/// The commits a run takes.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct Run {
    /// Newest first. Empty when the anchor is not a row of this graph; one commit when nothing else is taken.
    pub commits: Vec<RunCommit>,
    /// Whether it stopped at `MAX_RUN`: a further commit would have been taken. A target
    /// past `REACH` rows counts as the row at that distance and does not set it.
    pub capped: bool,
}

/// The commits of the run from commit `anchor` toward `to`, in `store`'s graph of `repo`.
///
/// Toward a row below the anchor: the anchor's first parents while they are at or above
/// that row. Toward a row above: that commit down to the anchor when its first parents
/// reach the anchor; otherwise the anchor's own line upward, as far as that row, each
/// commit's child being the nearest row above whose first parent it is, of its colour when
/// one is. `Newer` goes one such child above a commit, `Older` to a commit's first parent.
///
/// Ids must be full ids (`Internal` error otherwise). An anchor with no row gives no
/// commits; a target with no row (or nothing above or below it) gives the run up to it.
pub fn run(repo: &Repo, store: &GraphStore, anchor: &str, to: &RunTo) -> Result<Run> {
    let anchor = parse_oid(anchor)?;
    let target = parse_oid(match to {
        RunTo::Row(id) | RunTo::Newer(id) | RunTo::Older(id) => id,
    })?;
    let (anchor_row, target_row) = store.read_rows(|d| (d.row_of(anchor), d.row_of(target)));
    let Some(anchor_row) = anchor_row else {
        return Ok(Run {
            commits: Vec::new(),
            capped: false,
        });
    };
    let gix = repo.gix_for_read()?;
    let target_row = match (to, target_row) {
        (_, None) => anchor_row,
        (RunTo::Row(_), Some(row)) => row,
        (RunTo::Older(_), Some(row)) => match first_parent(&gix, target)? {
            Some(parent) => store.read_rows(|d| d.row_of(parent)).unwrap_or(row),
            None => row,
        },
        (RunTo::Newer(_), Some(row)) => {
            let mut above = Window::new(store, row.saturating_sub(REACH as usize), row);
            above.child(&gix, row)?.unwrap_or(row)
        }
    };
    span(&gix, store, anchor_row, target_row)
}

/// The run from row `anchor` toward row `target`.
fn span(gix: &gix::Repository, store: &GraphStore, anchor: usize, target: usize) -> Result<Run> {
    let reach = REACH as usize;
    let target = target.clamp(anchor.saturating_sub(reach), anchor + reach);
    let (rows, capped) = if target > anchor {
        down(gix, &mut Window::new(store, anchor, target), anchor)?
    } else if target < anchor {
        up(gix, &mut Window::new(store, target, anchor), anchor, target)?
    } else {
        (vec![anchor], false)
    };
    let commits = store.read_rows(|d| rows.iter().map(|&row| commit(d, row)).collect());
    Ok(Run { commits, capped })
}

/// From the anchor, the first parents in `window` (the anchor its first row): the rows,
/// newest first, and whether it stopped at [`MAX_RUN`].
fn down(gix: &gix::Repository, window: &mut Window, anchor: usize) -> Result<(Vec<usize>, bool)> {
    let mut rows = vec![anchor];
    let mut at = anchor;
    while let Some(next) = window.parent_row(gix, at)? {
        if rows.len() == MAX_RUN {
            return Ok((rows, true));
        }
        rows.push(next);
        at = next;
    }
    Ok((rows, false))
}

/// From the target (`window`'s first row) to the anchor (its last) by first parents, when
/// they reach it; otherwise the anchor's line upward. The rows, newest first, and whether
/// it stopped at [`MAX_RUN`].
fn up(
    gix: &gix::Repository,
    window: &mut Window,
    anchor: usize,
    target: usize,
) -> Result<(Vec<usize>, bool)> {
    let mut rows = vec![target];
    let mut at = target;
    while at != anchor {
        let Some(next) = window.parent_row(gix, at)? else {
            break;
        };
        rows.push(next);
        at = next;
    }
    if at == anchor {
        let over = rows.len().saturating_sub(MAX_RUN);
        rows.drain(..over);
        return Ok((rows, over > 0));
    }
    let mut rows = vec![anchor];
    let mut capped = false;
    let mut at = anchor;
    while let Some(child) = window.child(gix, at)? {
        if rows.len() == MAX_RUN {
            capped = true;
            break;
        }
        rows.push(child);
        at = child;
    }
    rows.reverse();
    Ok((rows, capped))
}

/// Rows `lo..=hi` of a store, read once: their ids, mapped back to rows, their colours,
/// and their first parents as they are read from the repository.
struct Window {
    /// The first row held; index `i` of each list is row `lo + i`.
    lo: usize,
    /// Each row's commit id.
    oids: Vec<ObjectId>,
    /// Each row's line colour.
    colors: Vec<u16>,
    /// Each id held, mapped to its row.
    rows: HashMap<ObjectId, usize>,
    /// Per row: `None` until read, then its commit's first parent.
    parents: Vec<Option<Option<ObjectId>>>,
}

impl Window {
    /// `hi` must be a known row.
    fn new(store: &GraphStore, lo: usize, hi: usize) -> Self {
        let (oids, colors): (Vec<ObjectId>, Vec<u16>) =
            store.read_rows(|d| (lo..=hi).map(|row| (d.oid(row), d.color(row))).unzip());
        let rows = oids.iter().zip(lo..).map(|(&id, row)| (id, row)).collect();
        let parents = vec![None; oids.len()];
        Window {
            lo,
            oids,
            colors,
            rows,
            parents,
        }
    }

    /// Row `row`'s commit's first parent.
    fn parent(&mut self, gix: &gix::Repository, row: usize) -> Result<Option<ObjectId>> {
        let i = row - self.lo;
        if let Some(parent) = self.parents[i] {
            return Ok(parent);
        }
        let parent = first_parent(gix, self.oids[i])?;
        self.parents[i] = Some(parent);
        Ok(parent)
    }

    /// The row of row `row`'s first parent, when it is in the window below `row`.
    fn parent_row(&mut self, gix: &gix::Repository, row: usize) -> Result<Option<usize>> {
        let Some(parent) = self.parent(gix, row)? else {
            return Ok(None);
        };
        Ok(self.rows.get(&parent).copied().filter(|&r| r > row))
    }

    /// The child that continues row `row`'s line upward: among the window's rows above it,
    /// the nearest whose first parent is its commit and whose colour is its colour, else
    /// the nearest whose first parent is its commit.
    fn child(&mut self, gix: &gix::Repository, row: usize) -> Result<Option<usize>> {
        let id = self.oids[row - self.lo];
        let color = self.colors[row - self.lo];
        for same in [true, false] {
            for r in (self.lo..row).rev() {
                if (self.colors[r - self.lo] == color) == same && self.parent(gix, r)? == Some(id) {
                    return Ok(Some(r));
                }
            }
        }
        Ok(None)
    }
}

/// Commit `id`'s first parent, read from the repository.
fn first_parent(gix: &gix::Repository, id: ObjectId) -> Result<Option<ObjectId>> {
    let commit = gix
        .find_commit(id)
        .map_err(|e| read_error(format!("Commit {id} could not be read."), e))?;
    Ok(commit.parent_ids().next().map(|p| p.detach()))
}

/// Row `row` as a run shows it, from the store alone.
fn commit(data: &Data, row: usize) -> RunCommit {
    RunCommit {
        oid: data.oid(row).to_string(),
        row: row as u32,
        summary: data.summary(row),
        author: data.author_name(row).to_string(),
        time: data.time(row),
        is_merge: data.is_merge(row),
    }
}

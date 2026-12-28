//! The commit graph: the newest commits reachable from HEAD, the branches and the tags (at
//! most a limit given when it starts), newest first with children above their parents,
//! each on a lane with the lines that join it to its parents. [`GraphStore`] walks the history on its own thread and answers row,
//! position and search queries while the walk is still going.
//!
//! A [`GraphScope`], given with the limit in [`GraphOptions`], narrows what the graph
//! shows. `CurrentBranch` changes only where the walk starts: HEAD and the upstream of the
//! checked-out branch instead of every reference. Labels are still read from every
//! reference, and order, lanes and the limit work as in `All`.
//!
//! `GraphOptions::priority` lists the priority branches, by name or by pattern (see
//! [`priority_glob`], which turns the list into branches). Each that is a local branch keeps
//! a lane, the first the leftmost, in every scope: its line (the commits reached from its
//! tip by first parents, or from its upstream's tip when reading at most 1,000 commits
//! shows that it is ahead and the branch has nothing of its own) runs there in the colour of its place, and a commit on several
//! lines is on the first. Every other commit and line stays right of those lanes. With
//! no such branch the rows are exactly those without the list.

mod history;
mod layout;
mod priority;
pub mod priority_glob;
mod run;
mod search;
mod store;
mod tips;

use serde::{Deserialize, Serialize};

use crate::read::refs::RefLabel;

pub use history::{
    HISTORY_PAGE, HistoryMatch, HistoryPage, HistoryPosition, HistoryQuery, MAX_HISTORY_QUERY,
    history_position, search_history,
};
pub use run::{MAX_RUN, REACH, Run, RunCommit, RunTo, run};
pub use store::{GraphStore, Matches};

/// Which commits a graph shows.
#[derive(
    Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash, Debug, Default,
)]
pub enum GraphScope {
    /// HEAD and every branch, remote branch and tag.
    #[default]
    All,
    /// HEAD and the upstream of the checked-out branch.
    CurrentBranch,
    /// What `All` walks; rows only for commits whose author e-mail is `GraphOptions::email`.
    Mine,
}

/// What a walk is asked for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GraphOptions {
    /// The most commits the walk loads; a history longer than this ends `truncated`.
    pub limit: u32,
    /// Which commits the graph shows.
    pub scope: GraphScope,
    /// The person's e-mail, as `Repo::user_email` gives it. Only `Mine` uses it.
    pub email: Option<String>,
    /// Priority branches: local branch short names and patterns, most significant first,
    /// turned into branches by [`priority_glob::expand`]. A name that is no local branch,
    /// or that is given again, is ignored, as is every branch past the 16th.
    pub priority: Vec<String>,
}

impl GraphOptions {
    /// Scope `All`, no e-mail, no priority branch.
    pub fn all(limit: u32) -> Self {
        GraphOptions {
            limit,
            scope: GraphScope::All,
            email: None,
            priority: Vec::new(),
        }
    }
}

/// A line between two rows: from a lane at this row's bottom to a lane at the next row's top.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Edge {
    /// The lane the line leaves at this row's bottom.
    pub from: u16,
    /// The lane the line reaches at the next row's top.
    pub to: u16,
    /// The line's colour number; the interface picks the palette.
    pub color: u16,
}

/// One commit as the graph shows it.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct GraphRow {
    /// The full 40-character id.
    pub oid: String,
    /// The lane the commit's dot sits in.
    pub lane: u16,
    /// The colour of the commit's line; colours are numbered, the interface picks the palette.
    pub color: u16,
    /// Every line leaving this row toward the next: the commit's own lines to its parents
    /// first (in parent order, each with `from == lane`), then the lines passing by,
    /// by lane. Empty for the last row when nothing continues below it.
    pub edges: Vec<Edge>,
    /// Whether the commit has more than one parent.
    pub is_merge: bool,
    /// The message's first paragraph on one line, decoded lossily.
    pub summary: String,
    /// The author's name.
    pub author: String,
    /// Author time, seconds since the Unix epoch.
    // The bindings refuse `i64` because values past 2^53 would round in JavaScript; seconds
    // stay far below that. `i32` here only selects the TypeScript type `number` (`f64` would
    // add `| null`); the value is still sent as the full `i64`.
    #[specta(type = i32)]
    pub time: i64,
    /// The references pointing at this commit as they were when the store started:
    /// HEAD, then local branches, remote branches and tags, each by name.
    pub refs: Vec<RefLabel>,
}

/// How many rows are ready, and whether the walk has finished.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GraphLen {
    /// Rows `0..known` are final and can be read.
    pub known: u32,
    /// The walk has ended: `known` will not grow.
    pub complete: bool,
    /// The walk stopped at its limit with history left: a commit was reached (a parent of
    /// a loaded commit, or one a reference points at) and not loaded. A history of exactly
    /// `limit` commits reports `false`: the walk ran out of commits, not room. Meaningful
    /// once `complete`.
    pub truncated: bool,
}

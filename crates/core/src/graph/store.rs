//! [`GraphStore`]: the walk thread and the compact rows it fills.
//!
//! The streaming walk ([`GraphStore::start`]) goes newest first by committer time and
//! publishes rows as it goes. A commit's time is lowered to its child's when the child is
//! older (clock skew), so a parent is never taken before a child that led to it. Commits
//! with the same time are taken together and placed children first. Each commit is read
//! once: when it is first reached, its parents, author, time and message are kept until it
//! is placed.
//!
//! Clock skew can still place a parent before a child reached by another path. The
//! streaming walk notices when it later takes that child and ends at once: it keeps the
//! rows placed before (none placed after would be right) and completes with
//! [`GraphStore::needs_exact`]. The exact walk ([`GraphStore::start_exact`]) takes the
//! same commits in the same order, writing each straight into the columns the finished
//! store keeps (in the order taken), then places them in topological order like
//! `git log --date-order`, working only on node numbers, and publishes when it is done.
//!
//! In scope `Mine` both walks take the same commits in the same order as in `All`, but
//! only the person's commits get rows; a row's lines go only to the parents that are the
//! person's too. The others count toward the limit and, in the streaming walk, as placed
//! for the test that notices clock skew, so `Mine` needs the exact walk exactly when `All`
//! does.
//!
//! With priority branches both walks keep the leftmost lanes for their lines and place
//! each commit on a line in its lane; [`Lines`] says which commit is on which line. It
//! learns that from the commits the walk reads, plus, per branch, at most 1,000 commits
//! (and never more than `limit`) to compare it with its upstream before the first row,
//! and in `CurrentBranch` at most `limit` to follow a line the walk does not start from,
//! just ahead of the rows being placed. The exact walk follows
//! those before it starts.
//!
//! Both walks stop after `limit` commits: the store never holds more, and no commit is
//! read unless it gets a row or is a parent of one (its line needs it), or a reference
//! points at it, besides what priority lines read as above.
//!
//! Per placed commit the store keeps its 20-byte id, author time, author (an index into a
//! table of distinct people), message (in one shared buffer) and the lane decisions in
//! [`Log`]: about 100 bytes plus the message. [`GraphRow`] values are built only for the
//! rows asked for.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::Thread;
use std::time::{Duration, Instant};

use gix::bstr::ByteSlice;
use gix::hash::ObjectId;
use gix::objs::commit::MessageRef;
use gix::prelude::Find;

use super::layout::{Column, Lanes, Log, Packed, TooManyLanes};
use super::priority::Lines;
use super::{GraphLen, GraphOptions, GraphRow, GraphScope, search};
use crate::read::read_error;
use crate::read::refs::{RefKind, RefLabel};
use crate::{CoreError, ErrorKind, Repo};

/// Least time between two progress reports.
const REPORT_EVERY: Duration = Duration::from_millis(100);
/// Rows the walk places before it shares them; fewer for the first screenful.
const PUBLISH_ROWS: usize = 1024;
/// Rows the walk places before its first share, so the first screenful shows soon.
const FIRST_PUBLISH_ROWS: usize = 128;
/// Longest the walk keeps placed rows to itself.
const PUBLISH_EVERY: Duration = Duration::from_millis(20);

/// The commit graph of one repository, as its references were when [`GraphStore::start`]
/// was called. Dropping the store stops its walk.
pub struct GraphStore {
    /// The rows and the stop flag, shared with the walk thread.
    shared: Arc<Shared>,
    /// The walk thread, unparked on drop so a wait before its last report ends at once;
    /// `None` when it could not be started.
    walker: Option<Thread>,
    /// The scope the store was started in.
    scope: GraphScope,
}

/// What the store and its walk thread share.
struct Shared {
    /// The rows. Readers hold the read lock for one call (or one search slice); the walk
    /// takes the write lock only briefly: to set the labels, to add placed rows, and to
    /// complete the store.
    data: RwLock<Data>,
    /// Set when the store is dropped: the walk stops at its next look and reports nothing
    /// more.
    stop: AtomicBool,
}

/// A commit author.
pub(super) struct Person {
    /// The name as the commit gives it, decoded lossily: repository text, which may hold
    /// any character and is passed on as it is.
    pub name: Box<str>,
    /// The e-mail as the commit gives it, decoded lossily.
    pub email: Box<str>,
}

/// Everything readers see. Rows `0..len.known` are final; the walk appends behind them.
#[derive(Default)]
pub(super) struct Data {
    /// Each row's lane decisions; lanes and edges are rebuilt from it only for the rows
    /// asked for.
    log: Log,
    /// Each commit's id, in column order (see `rows_to_nodes`).
    pub oids: Column<ObjectId>,
    /// Each commit's author time, in column order.
    times: Column<i64>,
    /// Each commit's author, as a number into `people`, in column order.
    pub authors: Column<u32>,
    /// Every distinct author met, by number: only appended to, so a number never changes.
    pub people: Vec<Person>,
    /// Every row's raw message.
    messages: Packed<u8>,
    /// The exact walk keeps the columns above in the order commits were reached: entry
    /// `row` is where row `row` is in them. Empty for the streaming walk, whose columns
    /// are in row order.
    rows_to_nodes: Vec<u32>,
    /// Row numbers sorted by id; filled when the walk completes.
    by_oid: Vec<u32>,
    /// The references pointing at each commit, read once before the walk starts and never
    /// updated: a store shows the references as they were when it started.
    labels: HashMap<ObjectId, Vec<RefLabel>>,
    /// Rows known, and whether the walk ended; what readers may read is bounded by it.
    pub len: GraphLen,
    /// Why the walk ended early, or the first problem it went on past.
    error: Option<CoreError>,
    /// `error` ended the walk (the rows after it were never placed); false for a problem
    /// the walk went on past (a reference to a missing commit, skipped).
    ended_by_error: bool,
    /// The streaming walk met a parent placed before its child.
    needs_exact: bool,
    /// Commits reached and not loaded when the walk stopped at its limit, sorted.
    unloaded: Vec<ObjectId>,
    /// In `Mine`: the commits taken and given no row (not the person's), sorted.
    hidden: Vec<ObjectId>,
}

impl Data {
    /// Where row `row` is in the columns.
    fn at(&self, row: usize) -> usize {
        match self.rows_to_nodes.get(row) {
            Some(&node) => node as usize,
            None => row,
        }
    }

    /// Rows held, known or not.
    fn rows(&self) -> usize {
        match self.rows_to_nodes.len() {
            0 => self.oids.len(),
            n => n,
        }
    }

    /// Row `row`'s commit id.
    pub fn oid(&self, row: usize) -> ObjectId {
        self.oids[self.at(row)]
    }

    /// Row `row`'s author, as a number into `people`.
    pub fn author(&self, row: usize) -> u32 {
        self.authors[self.at(row)]
    }

    /// Row `row`'s raw message.
    pub fn message(&self, row: usize) -> &[u8] {
        self.messages.get(self.at(row))
    }

    /// Row `row`'s message's first paragraph on one line.
    pub fn summary(&self, row: usize) -> String {
        summary(self.message(row))
    }

    /// Row `row`'s author's name.
    pub fn author_name(&self, row: usize) -> &str {
        &self.people[self.author(row) as usize].name
    }

    /// Row `row`'s author time.
    pub fn time(&self, row: usize) -> i64 {
        self.times[self.at(row)]
    }

    /// The colour of row `row`'s line.
    pub fn color(&self, row: usize) -> u16 {
        self.log.color(row)
    }

    /// Whether row `row`'s commit has more than one parent.
    pub fn is_merge(&self, row: usize) -> bool {
        self.log.is_merge(row)
    }

    /// The row of commit `id` among the rows known: a binary search once the walk is
    /// complete, a scan of every row known before.
    pub fn row_of(&self, id: ObjectId) -> Option<usize> {
        row_of(self, id)
    }

    /// Heap bytes held, for the benchmark's report.
    fn heap_bytes(&self) -> usize {
        self.log.heap_bytes()
            + self.oids.heap_bytes()
            + self.times.heap_bytes()
            + self.authors.heap_bytes()
            + self
                .people
                .iter()
                .map(|p| size_of::<Person>() + p.name.len() + p.email.len())
                .sum::<usize>()
            + self.messages.heap_bytes()
            + self.by_oid.capacity() * 4
            + self.unloaded.capacity() * size_of::<ObjectId>()
            + self.hidden.capacity() * size_of::<ObjectId>()
            + self.rows_to_nodes.capacity() * 4
            + self
                .labels
                .values()
                .map(|l| 64 + l.iter().map(|r| 40 + r.name.len()).sum::<usize>())
                .sum::<usize>()
    }
}

impl GraphStore {
    /// Starts walking `repo` on a new thread and returns at once. `on_progress` is called
    /// from that thread as rows become known, at most once every 100 ms; its last call has
    /// `complete: true`. It is not called again once the store is dropped.
    ///
    /// The store holds at most `limit` commits, the newest first: the walk takes commits
    /// newest first by committer time (lowered to a child's, as above) and stops after
    /// `limit`. It reads nothing more than those commits, their parents and the commits
    /// the references point at. A loaded commit's lines toward parents that are not loaded
    /// run off the bottom of the last row. With commit times far out of order, a loaded
    /// commit can lack its line up to a child that is not loaded (the child's time was
    /// older than the cut).
    ///
    /// `options.scope` chooses the commits the walk starts from: in `All` and `Mine` HEAD
    /// and every branch, remote branch and tag; in `CurrentBranch` HEAD and the upstream
    /// of the checked-out branch, when it has one that exists. Every scope labels rows
    /// with all the references pointing at them. In `Mine` only the commits whose author
    /// e-mail is `options.email` (both trimmed, case ignored) get rows, in the order `All`
    /// gives them, with lines only to parents that are the person's too; the others still
    /// count toward `limit`. With no e-mail nobody's commits are shown.
    pub fn start(
        repo: &Repo,
        options: GraphOptions,
        on_progress: impl Fn(GraphLen) + Send + 'static,
    ) -> GraphStore {
        Self::spawn(repo, Mode::Streaming, options, on_progress)
    }

    /// Like [`GraphStore::start`], with the same `limit` and the same commits, but takes
    /// all of them before placing any, so children always precede parents whatever the
    /// commit times. No rows are known until the walk is complete.
    pub fn start_exact(
        repo: &Repo,
        options: GraphOptions,
        on_progress: impl Fn(GraphLen) + Send + 'static,
    ) -> GraphStore {
        Self::spawn(repo, Mode::Exact, options, on_progress)
    }

    /// `GraphStore::spawn_with`, the walk on a new thread named `memegit-graph`.
    fn spawn(
        repo: &Repo,
        mode: Mode,
        options: GraphOptions,
        on_progress: impl Fn(GraphLen) + Send + 'static,
    ) -> Self {
        Self::spawn_with(repo, mode, options, on_progress, |walk| {
            std::thread::Builder::new()
                .name("memegit-graph".into())
                .spawn(walk)
                .map(|handle| handle.thread().clone())
        })
    }

    /// [`GraphStore::spawn`], the walk started by `start` (which may fail). When it cannot
    /// start, the store is complete with its error, and `on_progress` is told so once, as a
    /// walk's last call would be.
    fn spawn_with<F: Fn(GraphLen) + Send + 'static>(
        repo: &Repo,
        mode: Mode,
        options: GraphOptions,
        on_progress: F,
        start: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<std::thread::Thread>,
    ) -> Self {
        let scope = options.scope;
        let shared = Arc::new(Shared {
            data: RwLock::new(Data::default()),
            stop: AtomicBool::new(false),
        });
        let walk_shared = shared.clone();
        let repo = repo.clone();
        // Handed to the walk, or back here when it cannot start.
        let progress = Arc::new(std::sync::Mutex::new(Some(on_progress)));
        let take = |slot: &std::sync::Mutex<Option<F>>| {
            slot.lock().unwrap_or_else(|e| e.into_inner()).take()
        };
        let walk_progress = progress.clone();
        let spawned = start(Box::new(move || {
            let taken = walk_progress
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(on_progress) = taken {
                run(&repo, &walk_shared, mode, &options, on_progress);
            }
        }));
        let walker = match spawned {
            Ok(thread) => Some(thread),
            Err(e) => {
                let len = {
                    let mut data = write(&shared);
                    data.len.complete = true;
                    data.error = Some(read_error("Could not start reading the history.", e));
                    data.ended_by_error = true;
                    data.len
                };
                if let Some(on_progress) = take(&progress) {
                    on_progress(len);
                }
                None
            }
        };
        GraphStore {
            shared,
            walker,
            scope,
        }
    }

    /// Rows known so far, and whether the walk has ended.
    pub fn len(&self) -> GraphLen {
        read(&self.shared).len
    }

    /// Rows `start..end`, clamped to the rows known.
    ///
    /// Rows below `known` never change, so a row read once stays true for this store. Only
    /// the rows asked for are built: their lanes and edges are replayed from the nearest
    /// checkpoint at or below `start` (at most 255 rows more), under one hold of the read lock.
    pub fn rows(&self, start: u32, end: u32) -> Vec<GraphRow> {
        let data = read(&self.shared);
        let end = end.min(data.len.known);
        if start >= end {
            return Vec::new();
        }
        let placed = data.log.layout(start as usize, end as usize);
        placed
            .into_iter()
            .zip(start as usize..)
            .map(|(p, row)| {
                let oid = data.oid(row);
                GraphRow {
                    oid: oid.to_string(),
                    lane: p.lane,
                    color: p.color,
                    edges: p.edges,
                    is_merge: p.is_merge,
                    summary: data.summary(row),
                    author: data.author_name(row).to_string(),
                    time: data.time(row),
                    refs: data.labels.get(&oid).cloned().unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Runs `f` on the rows while holding a read of them. Rows `0..known` never change
    /// once known, so what `f` reads of them stays true for this store after it returns.
    pub(super) fn read_rows<R>(&self, f: impl FnOnce(&Data) -> R) -> R {
        f(&read(&self.shared))
    }

    /// The row of commit `oid` (a full 40-character id), if it is known yet.
    pub fn index_of(&self, oid: &str) -> Option<u32> {
        let id = parse_id(oid)?;
        row_of(&read(&self.shared), id).map(|row| row as u32)
    }

    /// Whether commit `oid` (a full 40-character id) was reached by the walk and not
    /// loaded because the walk stopped at its limit: a parent of a loaded commit, or a
    /// commit a reference points at. `false` for any other commit, loaded or not (one no
    /// reference reaches, such as a stash, or one older than those reached). Meaningful
    /// once complete.
    pub fn past_limit(&self, oid: &str) -> bool {
        let Some(id) = parse_id(oid) else {
            return false;
        };
        read(&self.shared).unloaded.binary_search(&id).is_ok()
    }

    /// Whether commit `oid` (a full 40-character id) has no row because of the scope.
    /// Always `false` in scope `All`, for a commit that has a row, for one `past_limit` is
    /// true for, and whenever the walk did not finish: before it is complete, when an
    /// error ended it (a problem it went on past does not count), or when it stopped
    /// because it [needs the exact order](GraphStore::needs_exact).
    ///
    /// In `CurrentBranch`: a commit a reference points at that the walk never reached
    /// (another branch, or a tag off this branch's history). A commit no reference points
    /// at, such as an ancestor of another branch, is not known to be outside: `false`.
    ///
    /// In `Mine`: a commit the walk took and gave no row, as it is not the person's.
    pub fn outside_scope(&self, oid: &str) -> bool {
        if self.scope == GraphScope::All {
            return false;
        }
        let Some(id) = parse_id(oid) else {
            return false;
        };
        let data = read(&self.shared);
        if !data.len.complete || data.ended_by_error || data.needs_exact {
            return false;
        }
        match self.scope {
            GraphScope::All => false,
            GraphScope::Mine => data.hidden.binary_search(&id).is_ok(),
            GraphScope::CurrentBranch => {
                data.labels.contains_key(&id)
                    && row_of(&data, id).is_none()
                    && data.unloaded.binary_search(&id).is_err()
            }
        }
    }

    /// Rows, ascending, whose full message or author name or email contains `query`
    /// (ignoring case), or whose id starts with `query` when it is at least four
    /// hexadecimal digits. Searches the rows known so far.
    pub fn search(&self, query: &str) -> Vec<u32> {
        self.search_capped(query, usize::MAX).rows
    }

    /// [`GraphStore::search`], at most `max` matches. The rows known when it starts are
    /// searched a slice at a time, the read lock held for one slice only, so the walk
    /// goes on publishing meanwhile (rows already known never change).
    pub fn search_capped(&self, query: &str, max: usize) -> Matches {
        let known = self.len().known as usize;
        let mut search = search::Search::new(query);
        let mut rows = Vec::new();
        let mut start = 0;
        while start < known {
            let end = (start + search::SLICE).min(known);
            let stopped = search.slice(&read(&self.shared), start..end, &mut rows, max);
            // The read lock is released here, between slices.
            #[cfg(test)]
            BETWEEN_SLICES.with(|hook| {
                if let Some(hook) = &*hook.borrow() {
                    hook(&self.shared);
                }
            });
            if let Some(row) = stopped {
                return Matches {
                    rows,
                    searched: row as u32,
                    capped: true,
                };
            }
            start = end;
        }
        Matches {
            rows,
            searched: known as u32,
            capped: false,
        }
    }

    /// Whether the streaming walk found commit times so far out of order that it placed
    /// a parent above its child. It then ends with the rows placed so far; a store from
    /// [`GraphStore::start_exact`] shows the history correctly. Meaningful once complete.
    pub fn needs_exact(&self) -> bool {
        read(&self.shared).needs_exact
    }

    /// Why the walk ended early, if it did: the rows before the problem are kept.
    pub fn error(&self) -> Option<CoreError> {
        read(&self.shared).error.clone()
    }

    /// Bytes of memory the store holds, approximately (for measurement).
    pub fn heap_bytes(&self) -> usize {
        read(&self.shared).heap_bytes()
    }
}

/// Tests only: a hook run with the store's shared state.
#[cfg(test)]
type SliceHook = Box<dyn Fn(&Shared)>;

#[cfg(test)]
thread_local! {
    /// Tests only: run between two slices of a search on this thread, with no lock held.
    static BETWEEN_SLICES: std::cell::RefCell<Option<SliceHook>> =
        const { std::cell::RefCell::new(None) };
}

/// What [`GraphStore::search_capped`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matches {
    /// Matching rows, ascending.
    pub rows: Vec<u32>,
    /// Rows searched, from the first: all the rows known when the search started, or,
    /// when `capped`, those up to where it stopped.
    pub searched: u32,
    /// It stopped at the most matches it gives; rows after `searched` were not searched.
    pub capped: bool,
}

impl Drop for GraphStore {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(walker) = &self.walker {
            walker.unpark();
        }
    }
}

/// The id `oid` names when it is a full 40-character hexadecimal id.
fn parse_id(oid: &str) -> Option<ObjectId> {
    let valid = oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit());
    ObjectId::from_hex(oid.to_ascii_lowercase().as_bytes())
        .ok()
        .filter(|_| valid)
}

/// The row of commit `id` among the rows known.
fn row_of(data: &Data, id: ObjectId) -> Option<usize> {
    let known = data.len.known as usize;
    let row = if data.by_oid.is_empty() {
        (0..known).find(|&row| data.oid(row) == id)?
    } else {
        let at = data
            .by_oid
            .binary_search_by(|&r| data.oid(r as usize).cmp(&id))
            .ok()?;
        data.by_oid[at] as usize
    };
    (row < known).then_some(row)
}

/// Locks the rows for reading, also after a thread panicked holding the lock.
fn read(shared: &Shared) -> RwLockReadGuard<'_, Data> {
    shared.data.read().unwrap_or_else(|e| e.into_inner())
}

/// Locks the rows for writing, also after a thread panicked holding the lock.
fn write(shared: &Shared) -> RwLockWriteGuard<'_, Data> {
    shared.data.write().unwrap_or_else(|e| e.into_inner())
}

/// A message's first paragraph on one line, lossily decoded.
fn summary(message: &[u8]) -> String {
    MessageRef::from_bytes(message)
        .summary()
        .to_str_lossy()
        .into_owned()
}

/// How the walk orders commits.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Newest first, publishing as it goes.
    Streaming,
    /// Every commit first, then a topological order.
    Exact,
}

/// The walk thread: walks, then completes the store, then makes the last report.
fn run(
    repo: &Repo,
    shared: &Shared,
    mode: Mode,
    options: &GraphOptions,
    on_progress: impl Fn(GraphLen) + Send,
) {
    run_with(repo, shared, mode, options, on_progress, Lanes::default());
}

/// [`run`], placing rows in `lanes`.
fn run_with(
    repo: &Repo,
    shared: &Shared,
    mode: Mode,
    options: &GraphOptions,
    on_progress: impl Fn(GraphLen) + Send,
    lanes: Lanes,
) {
    let trail = Trail::new(on_progress);
    // The trailing report's timer, if one starts, ends with the walk's reports.
    std::thread::scope(|scope| {
        let mut reporter = Reporter::new(shared, &trail, scope);
        walk_and_complete(repo, shared, mode, options, lanes, &mut reporter);
    });
}

/// The body of [`run_with`]: walks, completes the store, then makes the last report.
fn walk_and_complete<F: Fn(GraphLen) + Send>(
    repo: &Repo,
    shared: &Shared,
    mode: Mode,
    options: &GraphOptions,
    lanes: Lanes,
    reporter: &mut Reporter<'_, '_, F>,
) {
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
        // A handle of the walk's own, so the pack and index pages the walk reads are
        // unmapped (and leave resident memory) when it ends.
        let gix = match repo.gix_for_read() {
            Ok(gix) => gix,
            Err(e) => return (Err(e), true, false, false, Vec::new(), Vec::new()),
        };
        let mut walk = Walk::new(gix, shared, mode, options);
        walk.lanes = lanes;
        let result = walk.run(reporter);
        walk.publish(reporter, false);
        let ended = result.is_err();
        let result = match walk.problem.take() {
            Some(problem) if result.is_ok() => Err(problem),
            _ => result,
        };
        let unloaded = std::mem::take(&mut walk.unloaded);
        let mut hidden = std::mem::take(&mut walk.hidden);
        hidden.sort_unstable();
        hidden.shrink_to_fit();
        (
            result,
            ended,
            walk.inexact,
            walk.truncated,
            unloaded,
            hidden,
        )
    }));
    let (error, ended_by_error, needs_exact, truncated, unloaded, hidden) = match outcome {
        Ok((result, ended, inexact, truncated, unloaded, hidden)) => {
            (result.err(), ended, inexact, truncated, unloaded, hidden)
        }
        Err(_) => (
            Some(CoreError::new(
                ErrorKind::Internal,
                "Reading the history stopped unexpectedly.",
            )),
            true,
            false,
            false,
            Vec::new(),
            Vec::new(),
        ),
    };
    if shared.stop.load(Ordering::Relaxed) {
        return;
    }
    let by_oid = {
        let data = read(shared);
        let mut by_oid: Vec<u32> = (0..data.rows() as u32).collect();
        by_oid.sort_unstable_by_key(|&r| data.oid(r as usize));
        by_oid
    };
    let len = {
        let mut data = write(shared);
        data.by_oid = by_oid;
        data.log.shrink_to_fit();
        data.people.shrink_to_fit();
        data.messages.shrink_to_fit();
        data.len = GraphLen {
            known: data.rows() as u32,
            complete: true,
            truncated,
        };
        data.error = error;
        data.ended_by_error = ended_by_error;
        data.needs_exact = needs_exact;
        data.unloaded = unloaded;
        data.hidden = hidden;
        data.len
    };
    reporter.finish(len);
}

/// The progress callback and its pacing, shared by the walk and the trailing report's
/// timer: every call of the callback is made under its lock.
struct Trail<F> {
    /// The callback and its pacing, locked for every call of the callback.
    state: std::sync::Mutex<TrailState<F>>,
    /// Wakes the timer: a report held back, or the reports ended.
    wake: std::sync::Condvar,
}

/// What `Trail` keeps under its lock.
struct TrailState<F> {
    /// The caller's progress callback.
    on_progress: F,
    /// When the callback was last called.
    last: Option<Instant>,
    /// The newest report held back by the pacing, not delivered yet.
    held: Option<GraphLen>,
    /// Set once the walk's reports end (its last report, or the walk stopped): the timer
    /// delivers nothing more and ends.
    done: bool,
}

impl<F: Fn(GraphLen) + Send> Trail<F> {
    /// Nothing reported yet, nothing held back.
    fn new(on_progress: F) -> Self {
        Trail {
            state: std::sync::Mutex::new(TrailState {
                on_progress,
                last: None,
                held: None,
                done: false,
            }),
            wake: std::sync::Condvar::new(),
        }
    }

    /// Locks the state, also after a thread panicked holding it.
    fn lock(&self) -> std::sync::MutexGuard<'_, TrailState<F>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The trailing report's timer: delivers a report held back once [`REPORT_EVERY`] has
    /// passed since the last call, when no other came first; never while the store is
    /// dropped. Wakes only for a report held back.
    fn run_timer(&self, shared: &Shared) {
        let mut state = self.lock();
        loop {
            if state.done {
                return;
            }
            let Some(len) = state.held else {
                state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let due = state.last.map_or_else(Instant::now, |t| t + REPORT_EVERY);
            let now = Instant::now();
            if now < due {
                state = self
                    .wake
                    .wait_timeout(state, due - now)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            }
            state.held = None;
            if !shared.stop.load(Ordering::Relaxed) {
                state.last = Some(now);
                (state.on_progress)(len);
            }
        }
    }
}

/// Calls the progress callback at most once per [`REPORT_EVERY`]; a report held back is
/// delivered when the interval has passed and no other came (a quiet stretch of the walk
/// never shows a stale count), by a timer thread started at the first report held back.
struct Reporter<'scope, 'env, F> {
    /// For the stop flag: nothing is reported once the store is dropped.
    shared: &'env Shared,
    /// The callback and its pacing, shared with the timer.
    trail: &'env Trail<F>,
    /// Where the timer thread is started, so it ends before the walk thread does.
    scope: &'scope std::thread::Scope<'scope, 'env>,
    /// Whether the timer has been started (or could not be).
    timer: bool,
}

impl<'scope, 'env, F: Fn(GraphLen) + Send> Reporter<'scope, 'env, F> {
    /// A reporter whose timer is not started yet.
    fn new(
        shared: &'env Shared,
        trail: &'env Trail<F>,
        scope: &'scope std::thread::Scope<'scope, 'env>,
    ) -> Self {
        Reporter {
            shared,
            trail,
            scope,
            timer: false,
        }
    }

    /// Reports `len` now if `REPORT_EVERY` has passed since the last call, else holds it
    /// back for the timer (replacing any report held back), starting the timer the first
    /// time.
    fn progress(&mut self, len: GraphLen) {
        let mut state = self.trail.lock();
        if state.done {
            return;
        }
        if state.last.is_none_or(|t| t.elapsed() >= REPORT_EVERY) {
            state.last = Some(Instant::now());
            state.held = None;
            (state.on_progress)(len);
            return;
        }
        state.held = Some(len);
        drop(state);
        if !self.timer {
            self.timer = true;
            let (trail, shared) = (self.trail, self.shared);
            // Without a timer a report held back waits for the next one, as before.
            let _ = std::thread::Builder::new()
                .name("memegit-graph-report".into())
                .spawn_scoped(self.scope, move || trail.run_timer(shared));
        }
        self.trail.wake.notify_all();
    }

    /// Ends the reports held back: the timer delivers nothing more.
    fn end_trailing(&self) -> Option<Instant> {
        let mut state = self.trail.lock();
        state.done = true;
        state.held = None;
        let last = state.last;
        drop(state);
        self.trail.wake.notify_all();
        last
    }

    /// The final report: waits out the rest of the interval rather than skipping it.
    fn finish(&mut self, len: GraphLen) {
        if let Some(last) = self.end_trailing() {
            let due = last + REPORT_EVERY;
            while Instant::now() < due {
                if self.shared.stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::park_timeout(due - Instant::now());
            }
        }
        if !self.shared.stop.load(Ordering::Relaxed) {
            (self.trail.lock().on_progress)(len);
        }
    }
}

impl<F> Drop for Reporter<'_, '_, F> {
    /// A walk that stopped before its last report: the timer ends.
    fn drop(&mut self) {
        self.trail
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .done = true;
        self.trail.wake.notify_all();
    }
}

/// Where a reached commit stands.
#[derive(Clone, Copy, PartialEq)]
enum Status {
    /// Read and queued; its parents are not read yet.
    Queued,
    /// Taken from the queue in the current same-time group; waiting to be placed.
    Taken,
    /// Given its row (or, in `Mine`, counted as placed without one).
    Placed,
}

/// A reached commit, held until it is placed.
struct Pending {
    /// The commit's id.
    oid: ObjectId,
    /// Its parent ids as read (none at a shallow boundary); emptied when it is taken.
    parents: Vec<ObjectId>,
    /// Its parents' walk nodes, set when it is taken: without repeats, without itself, and
    /// without a parent already placed.
    parent_nodes: Vec<u32>,
    /// Whether the commit object names more than one parent.
    is_merge: bool,
    /// Its author, as a number into the people met.
    author: u32,
    /// Author time.
    time: i64,
    /// Committer time, as read.
    committed: i64,
    /// The raw message, moved into the store when the commit is placed.
    message: Vec<u8>,
}

/// Rows placed but not yet shared with readers.
#[derive(Default)]
struct Chunk {
    /// The placed rows' lane decisions.
    log: Log,
    /// The placed rows' ids.
    oids: Vec<ObjectId>,
    /// The placed rows' author times.
    times: Vec<i64>,
    /// The placed rows' authors, as numbers into the people met.
    authors: Vec<u32>,
    /// People first met since the last share, in number order.
    people: Vec<Person>,
    /// The placed rows' raw messages, one after another.
    messages: Vec<u8>,
    /// Where each placed row's message ends in `messages`.
    message_ends: Vec<usize>,
}

/// One walk of the history, on the walk thread: what it has reached, what waits to be
/// placed, and the rows not yet shared.
struct Walk<'a> {
    /// The walk's own handle: the pack and index pages it maps go when the walk ends.
    gix: gix::Repository,
    /// The store's rows and stop flag.
    shared: &'a Shared,
    /// Streaming or exact.
    mode: Mode,
    /// Commits the store may hold.
    limit: usize,
    /// Which commits the walk starts from, and which get rows.
    scope: GraphScope,
    /// In `Mine`: the person's e-mail, trimmed and lowercased; `None` when empty.
    email: Option<String>,
    /// Per person (by number): whether their commits get rows.
    shown: Vec<bool>,
    /// Commits taken and given no row, in the order taken.
    hidden: Vec<ObjectId>,
    /// Commits taken from the queue.
    taken: usize,
    /// The walk stopped at `limit` with commits reached and not taken.
    truncated: bool,
    /// Those commits, sorted.
    unloaded: Vec<ObjectId>,
    /// A parent was placed before its child: no more rows are placed.
    inexact: bool,
    /// Walk node number of every commit reached.
    nodes: gix::hashtable::HashMap<ObjectId, u32>,
    /// Committer time, lowered to a child's when the child is older.
    times: Vec<i64>,
    /// Per walk node: queued, taken or placed.
    status: Vec<Status>,
    /// Commits reached and not placed yet, by walk node, with what was read of them.
    pending: HashMap<u32, Pending>,
    /// Queued nodes by committer time (as lowered), newest first, then the lowest node. A
    /// node whose time is lowered is pushed again; the older entry is skipped when popped.
    queue: BinaryHeap<(i64, Reverse<u32>)>,
    /// Commits taken with the same time, in the order taken.
    group: Vec<u32>,
    /// The committer time of the commits in `group`.
    group_time: i64,
    /// Which lane waits for which commit, as the rows are placed.
    lanes: Lanes,
    /// Priority branches: local branch short names, most significant first.
    priority: Vec<String>,
    /// Which walk node is on which priority line.
    lines: Lines,
    /// Each person met, keyed by their name, a NUL byte and their e-mail: their number.
    people: HashMap<Vec<u8>, u32>,
    /// Scratch for building a key of `people`, reused for every commit.
    person_key: Vec<u8>,
    /// The commits at a shallow clone's boundary: their parents are never looked up.
    shallow: HashSet<ObjectId>,
    /// Scratch for a commit object's bytes, reused for every read.
    buf: Vec<u8>,
    /// Rows placed and not shared yet.
    chunk: Chunk,
    /// Rows placed so far.
    placed: usize,
    /// `placed` at the last share: zero until the first.
    published: usize,
    /// When rows were last shared. Once `PUBLISH_EVERY` has passed, the rows placed are
    /// shared at the next end of a same-time group; the last row placed stays held back.
    last_publish: Instant,
    /// The first problem that did not stop the walk.
    problem: Option<CoreError>,
}

impl<'a> Walk<'a> {
    /// A walk of `options` that has reached nothing yet; reads only the shallow boundary.
    fn new(gix: gix::Repository, shared: &'a Shared, mode: Mode, options: &GraphOptions) -> Self {
        let shallow = match gix.shallow_commits() {
            Ok(Some(commits)) => commits.iter().copied().collect(),
            _ => HashSet::new(),
        };
        Walk {
            gix,
            shared,
            mode,
            limit: options.limit as usize,
            scope: options.scope,
            email: options
                .email
                .as_deref()
                .map(|e| e.trim().to_lowercase())
                .filter(|e| !e.is_empty()),
            shown: Vec::new(),
            hidden: Vec::new(),
            taken: 0,
            truncated: false,
            unloaded: Vec::new(),
            inexact: false,
            nodes: Default::default(),
            times: Vec::new(),
            status: Vec::new(),
            pending: HashMap::new(),
            queue: BinaryHeap::new(),
            group: Vec::new(),
            group_time: 0,
            lanes: Lanes::default(),
            priority: options.priority.clone(),
            lines: Lines::default(),
            people: HashMap::new(),
            person_key: Vec::new(),
            shallow,
            buf: Vec::new(),
            chunk: Chunk::default(),
            placed: 0,
            published: 0,
            last_publish: Instant::now(),
            problem: None,
        }
    }

    /// Whether the store was dropped: asked at every commit taken and every reference read.
    fn stopped(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }

    /// Reaches the references' commits, then walks: the streaming walk takes and places
    /// commits a same-time group at a time, sharing rows every `PUBLISH_ROWS` (fewer for
    /// the first) or `PUBLISH_EVERY`; the exact walk goes to `Walk::run_exact`. Ends early
    /// when the store is dropped, when the order is found wrong, at a read error, or when
    /// the lanes run out.
    fn run<F: Fn(GraphLen) + Send>(
        &mut self,
        reporter: &mut Reporter<'_, '_, F>,
    ) -> crate::Result<()> {
        let tips = self.tips();
        for tip in tips {
            if self.stopped() {
                return Ok(());
            }
            // A reference to something other than a commit (a tag of a tree) has no row.
            // One to a missing object has none either; the rest of the history still shows.
            match self.reach(tip, i64::MAX) {
                Ok(_) | Err(Reach::NotACommit) => {}
                Err(Reach::Missing) => {
                    self.problem.get_or_insert(missing(tip));
                }
                Err(Reach::Failed(e)) => return Err(e),
            }
        }
        let nodes = &self.nodes;
        self.lines.begin(&self.gix, |id| nodes.contains_key(id));
        if self.mode == Mode::Exact {
            self.advance_lines(i64::MIN);
            return self.run_exact();
        }
        self.last_publish = Instant::now();
        while let Some(node) = self.next() {
            if self.stopped() {
                return Ok(());
            }
            let time = self.times[node as usize];
            self.advance_lines(time);
            if !self.group.is_empty() && time != self.group_time {
                self.place_group()?;
                if self.chunk.oids.len() >= self.publish_threshold()
                    || self.last_publish.elapsed() >= PUBLISH_EVERY
                {
                    self.publish(reporter, true);
                }
            }
            self.group_time = time;
            self.group.push(node);
            let result = self.take(node);
            if self.inexact {
                // This group holds the child whose parent is already placed: the walk
                // ends with the rows placed before it (and any error reading on).
                self.group.clear();
                return result;
            }
            if result.is_err() {
                self.place_group()?;
                return result;
            }
        }
        self.place_group()
    }

    /// Moves the priority lines' cursors on past the commits with a committer time of at
    /// least `until`, before a commit of that time is placed.
    fn advance_lines(&mut self, until: i64) {
        let (nodes, status) = (&self.nodes, &self.status);
        self.lines.advance(until, &self.gix, |id| {
            let &node = nodes.get(id)?;
            Some((node, status[node as usize] == Status::Placed))
        });
    }

    /// Takes the next commit from the queue (newest committer time first), or `None` when
    /// the queue is empty or `limit` commits are taken. In that last case, a commit still
    /// queued sets `truncated`, and the commits still queued are kept in `unloaded`.
    fn next(&mut self) -> Option<u32> {
        while let Some((time, Reverse(node))) = self.queue.pop() {
            let n = node as usize;
            if self.status[n] != Status::Queued || self.times[n] != time {
                continue; // superseded by an entry with a lower time
            }
            if self.taken == self.limit {
                self.truncated = true;
                // Every commit reached and not taken is still pending.
                let status = &self.status;
                self.unloaded = self
                    .pending
                    .iter()
                    .filter(|&(&n, _)| status[n as usize] == Status::Queued)
                    .map(|(_, p)| p.oid)
                    .collect();
                self.unloaded.sort_unstable();
                return None;
            }
            self.taken += 1;
            self.status[n] = Status::Taken;
            return Some(node);
        }
        None
    }

    /// The exact walk: takes the commits the streaming walk would, writing each into
    /// [`Reached`], links each to its parents by node number, places them all (a commit
    /// once all its loaded children are placed, the newest committer time first, then the
    /// order taken), and hands the columns and layout to the store. Parents not taken
    /// keep their lines open below the last row.
    fn run_exact(&mut self) -> crate::Result<()> {
        let mut reached = Reached::default();
        let mut parents: Packed<u32> = Packed::default();
        let mut taken = Vec::new();
        let mut result = Ok(());
        while let Some(node) = self.next() {
            if self.stopped() {
                return Ok(());
            }
            result = self.take(node);
            let Some(commit) = self.pending.remove(&node) else {
                continue;
            };
            taken.push(node);
            reached.oids.push(commit.oid);
            reached.times.push(commit.time);
            reached.authors.push(commit.author);
            // In `Mine` a commit not the person's gets no row, and nothing reads its
            // message: an empty one keeps the columns aligned.
            let hidden = self.scope == GraphScope::Mine && !self.shown[commit.author as usize];
            reached
                .messages
                .push(if hidden { &[] } else { &commit.message[..] });
            reached.committed.push(commit.committed);
            reached.merges.push(commit.is_merge);
            parents.push(&commit.parent_nodes);
            if result.is_err() {
                break;
            }
        }
        // Walk node numbers become row numbers in `reached`; a parent not taken gets a
        // number from `count` up, which no row has. Every parent stays linked, in order,
        // so `lay_out_exact` knows a row's first parent; in `Mine` it drops the lines to
        // those not the person's.
        let count = taken.len() as u32;
        let mine = self.scope == GraphScope::Mine;
        let mut index = vec![None; self.times.len()];
        for (i, &node) in taken.iter().enumerate() {
            index[node as usize] = Some(i as u32);
        }
        let mut linked: Packed<u32> = Packed::default();
        let mut list = Vec::new();
        for row in 0..taken.len() {
            list.clear();
            list.extend(
                parents
                    .get(row)
                    .iter()
                    .map(|&p| index[p as usize].unwrap_or(count + p)),
            );
            linked.push(&list);
        }
        // In `Mine`, per number `linked` uses: whether it is the person's. A parent not
        // taken is when it is still pending and theirs.
        let rows_shown: Option<Vec<bool>> = mine.then(|| {
            let (pending, shown) = (&self.pending, &self.shown);
            (0..taken.len())
                .map(|row| shown[reached.authors[row] as usize])
                .chain((0..self.times.len() as u32).map(|p| {
                    pending
                        .get(&p)
                        .is_some_and(|parent| shown[parent.author as usize])
                }))
                .collect()
        });
        if let Some(rows_shown) = &rows_shown {
            self.hidden = (0..taken.len())
                .filter(|&row| !rows_shown[row])
                .map(|row| reached.oids[row])
                .collect();
        }
        self.lines.renumber(&taken, |row| {
            let &first = parents.get(row).first()?;
            index[first as usize]
        });
        // Only row numbers from here on.
        drop(parents);
        self.nodes = Default::default();
        self.pending = HashMap::new();
        self.queue = BinaryHeap::new();

        let shared = self.shared;
        let stop = || shared.stop.load(Ordering::Relaxed);
        let Some((log, order, placed)) = lay_out_exact(
            &linked,
            &reached.committed,
            &reached.merges,
            rows_shown.as_deref(),
            &mut self.lanes,
            &mut self.lines,
            stop,
        ) else {
            return Ok(());
        };
        if result.is_ok() {
            result = placed.map_err(too_many_lanes);
        }
        // The rows placed before any problem are kept, as in the streaming walk.
        if !order.is_empty() {
            let mut data = write(self.shared);
            data.log = log;
            data.oids = reached.oids;
            data.times = reached.times;
            data.authors = reached.authors;
            data.messages = reached.messages;
            data.people.append(&mut self.chunk.people);
            data.rows_to_nodes = order;
        }
        result
    }

    /// Rows placed before a share: `FIRST_PUBLISH_ROWS` until the first, then
    /// `PUBLISH_ROWS`.
    fn publish_threshold(&self) -> usize {
        if self.published == 0 {
            FIRST_PUBLISH_ROWS
        } else {
            PUBLISH_ROWS
        }
    }

    /// Shares the placed rows with readers. While the walk goes on, the last row placed is
    /// held back: its lines depend on the row after it.
    fn publish<F: Fn(GraphLen) + Send>(
        &mut self,
        reporter: &mut Reporter<'_, '_, F>,
        report: bool,
    ) {
        let len = self.share_rows();
        if report && len.known > 0 && !self.stopped() {
            reporter.progress(len);
        }
    }

    /// Moves the placed rows into the shared data.
    fn share_rows(&mut self) -> GraphLen {
        self.last_publish = Instant::now();
        if self.chunk.oids.is_empty() {
            return read(self.shared).len;
        }
        let len = {
            let mut data = write(self.shared);
            let chunk = std::mem::take(&mut self.chunk);
            data.log.append(&mut { chunk.log });
            for oid in chunk.oids {
                data.oids.push(oid);
            }
            for time in chunk.times {
                data.times.push(time);
            }
            for author in chunk.authors {
                data.authors.push(author);
            }
            data.people.extend(chunk.people);
            let mut start = 0;
            for end in chunk.message_ends {
                data.messages.push(&chunk.messages[start..end]);
                start = end;
            }
            data.len.known = self.placed.saturating_sub(1) as u32;
            data.len
        };
        self.published = self.placed;
        len
    }
    /// Reads HEAD and every branch, remote branch and tag, records their labels for the
    /// rows (in every scope), and returns the commits the walk starts from. In `All` and
    /// `Mine`: the commits they all point at, HEAD first, then by reference name. In
    /// `CurrentBranch`: HEAD's commit, then the commit of the checked-out branch's
    /// upstream (see [`upstream_of`]) when it has one.
    fn tips(&mut self) -> Vec<ObjectId> {
        let mut tips = Vec::new();
        let mut labels: HashMap<ObjectId, Vec<RefLabel>> = HashMap::new();
        let every_ref = self.scope != GraphScope::CurrentBranch;
        if let Ok(head) = self.gix.head() {
            if let Some(id) = head.id() {
                let id = id.detach();
                tips.push(id);
                labels.entry(id).or_default().push(RefLabel {
                    name: "HEAD".into(),
                    kind: RefKind::Head,
                });
            }
            if !every_ref
                && let Some(branch) = head.referent_name()
                && let Some(upstream) = upstream_of(&self.gix, branch)
            {
                tips.push(upstream);
            }
        }
        let mut refs = Vec::new();
        if let Ok(platform) = self.gix.references() {
            let lists = [
                (platform.local_branches(), RefKind::Local),
                (platform.remote_branches(), RefKind::Remote),
                (platform.tags(), RefKind::Tag),
            ];
            for (iter, kind) in lists {
                let Ok(iter) = iter else { continue };
                // A reference that cannot be read has no label; the rest still show.
                for mut reference in iter.flatten() {
                    if self.stopped() {
                        return Vec::new();
                    }
                    // `origin/HEAD` only names another remote branch.
                    if kind == RefKind::Remote && reference.target().try_name().is_some() {
                        continue;
                    }
                    // Peeling fails for a missing object: keep the id so the walk reports it.
                    let target = reference.target().try_id().map(ToOwned::to_owned);
                    let Some(id) = reference.peel_to_id().ok().map(|id| id.detach()).or(target)
                    else {
                        continue;
                    };
                    let full = reference.name().as_bstr().to_owned();
                    let name = reference.name().shorten().to_str_lossy().into_owned();
                    refs.push((full, kind.clone(), name, id));
                }
            }
        }
        refs.sort_by(|a, b| a.0.cmp(&b.0));
        if !self.priority.is_empty() {
            let locals: HashMap<&str, (&gix::bstr::BString, ObjectId)> = refs
                .iter()
                .filter(|r| r.1 == RefKind::Local)
                .map(|(full, _, name, id)| (name.as_str(), (full, *id)))
                .collect();
            let branch = |name: &str| {
                let &(full, id) = locals.get(name)?;
                Some((gix::refs::FullName::try_from(full.clone()).ok()?, id))
            };
            self.lines = Lines::new(&self.gix, &self.priority, branch, self.limit);
        }
        self.lanes.reserve(self.lines.len());
        for (_, kind, name, id) in refs {
            if every_ref {
                tips.push(id);
            }
            labels.entry(id).or_default().push(RefLabel { name, kind });
        }
        // Every other worktree's HEAD: a label, and a tip (a detached one may be the only
        // way to its commits).
        for worktree in crate::read::worktrees::list(&self.gix) {
            let Some(id) = worktree
                .head
                .as_deref()
                .and_then(|h| ObjectId::from_hex(h.as_bytes()).ok())
            else {
                continue;
            };
            if worktree.is_current {
                continue;
            }
            if every_ref {
                tips.push(id);
            }
            labels.entry(id).or_default().push(RefLabel {
                name: worktree.path,
                kind: RefKind::Worktree,
            });
        }
        let rank = |kind: &RefKind| match kind {
            RefKind::Head => 0,
            RefKind::Local => 1,
            RefKind::Remote => 2,
            RefKind::Worktree => 3,
            RefKind::Tag => 4,
        };
        for list in labels.values_mut() {
            list.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then(a.name.cmp(&b.name)));
        }
        write(self.shared).labels = labels;
        tips
    }

    /// The walk node of commit `id`, reading and queueing it the first time it is reached.
    /// `bound` is the time of the child it was reached from (`i64::MAX` for a reference).
    fn reach(&mut self, id: ObjectId, bound: i64) -> Result<u32, Reach> {
        if let Some(&node) = self.nodes.get(&id) {
            return Ok(node);
        }
        let (mut parents, mut message) = (Vec::new(), Vec::new());
        let header = self.decode(id, &mut parents, |m| message.extend_from_slice(m))?;
        let pending = Pending {
            oid: id,
            is_merge: header.is_merge,
            parents,
            parent_nodes: Vec::new(),
            author: header.author,
            time: header.time,
            committed: header.committed,
            message,
        };
        let node = self.times.len() as u32;
        let time = header.committed.min(bound);
        self.nodes.insert(id, node);
        self.lines.reached(&id);
        self.times.push(time);
        self.status.push(Status::Queued);
        self.pending.insert(node, pending);
        self.queue.push((time, Reverse(node)));
        Ok(node)
    }

    /// Reads commit `id`: appends its parents to `parents` (none for a shallow clone's
    /// boundary commits, whose parents were never fetched) and hands its raw message to
    /// `message`.
    fn decode(
        &mut self,
        id: ObjectId,
        parents: &mut Vec<ObjectId>,
        message: impl FnOnce(&[u8]),
    ) -> Result<Header, Reach> {
        let failed =
            |e: gix::Error| Reach::Failed(read_error(format!("Commit {id} could not be read."), e));
        let data = self
            .gix
            .objects
            .try_find(&id, &mut self.buf)
            .map_err(failed)?
            .ok_or(Reach::Missing)?;
        if data.kind != gix::objs::Kind::Commit {
            return Err(Reach::NotACommit);
        }
        let commit =
            gix::objs::CommitRef::from_bytes(data.data, data.object_hash).map_err(failed)?;
        let committed = commit.committer().map_or(0, |c| c.seconds());
        let people = (
            &mut self.people,
            &mut self.person_key,
            &mut self.chunk.people,
        );
        let (author, time, email) = match commit.author() {
            Ok(a) => (intern(people, a.name, a.email), a.seconds(), a.email),
            Err(_) => (intern(people, "".into(), "".into()), committed, "".into()),
        };
        // Decided once per person, when they are first met.
        if author as usize == self.shown.len() {
            let shown = self.scope != GraphScope::Mine
                || self
                    .email
                    .as_deref()
                    .is_some_and(|e| email.to_str_lossy().trim().to_lowercase() == e);
            self.shown.push(shown);
        }
        if !self.shallow.contains(&id) {
            parents.extend(commit.parents());
        }
        message(commit.message);
        Ok(Header {
            committed,
            author,
            time,
            is_merge: commit.parents.len() > 1,
        })
    }

    /// Reads the parents of `node`, just taken from the queue.
    fn take(&mut self, node: u32) -> crate::Result<()> {
        let time = self.times[node as usize];
        let Some(pending) = self.pending.get_mut(&node) else {
            return Ok(());
        };
        let child = pending.oid;
        let parents = std::mem::take(&mut pending.parents);
        let mut nodes = Vec::with_capacity(parents.len());
        let mut result = Ok(());
        for parent in parents {
            let p = match self.reach(parent, time) {
                Ok(p) => p,
                Err(Reach::Missing) => {
                    result = Err(missing(parent));
                    break;
                }
                Err(Reach::NotACommit) => {
                    result = Err(not_a_commit(child, parent));
                    break;
                }
                Err(Reach::Failed(e)) => {
                    result = Err(e);
                    break;
                }
            };
            if p == node || nodes.contains(&p) {
                continue;
            }
            match self.status[p as usize] {
                // Placed before this child (clocks far out of order): the streaming
                // layout is wrong from here on.
                Status::Placed => {
                    self.inexact = true;
                    continue;
                }
                Status::Taken => {}
                Status::Queued => {
                    if time < self.times[p as usize] {
                        self.times[p as usize] = time;
                        self.queue.push((time, Reverse(p)));
                    }
                }
            }
            nodes.push(p);
        }
        if let Some(pending) = self.pending.get_mut(&node) {
            pending.parent_nodes = nodes;
        }
        result
    }

    /// Places the commits taken with the same time: children first, otherwise in the
    /// order they were taken.
    fn place_group(&mut self) -> crate::Result<()> {
        let group = std::mem::take(&mut self.group);
        if let [node] = group[..] {
            return self.place(node);
        }
        let position: HashMap<u32, usize> =
            group.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let parents_of = |walk: &Self, node: u32| {
            walk.pending
                .get(&node)
                .map(|p| p.parent_nodes.clone())
                .unwrap_or_default()
        };
        let mut children = vec![0usize; group.len()];
        for &node in &group {
            for parent in parents_of(self, node) {
                if let Some(&i) = position.get(&parent) {
                    children[i] += 1;
                }
            }
        }
        let mut ready: BinaryHeap<Reverse<usize>> = (0..group.len())
            .filter(|&i| children[i] == 0)
            .map(Reverse)
            .collect();
        while let Some(Reverse(i)) = ready.pop() {
            let parents = parents_of(self, group[i]);
            self.place(group[i])?;
            for parent in parents {
                if let Some(&j) = position.get(&parent) {
                    children[j] -= 1;
                    if children[j] == 0 {
                        ready.push(Reverse(j));
                    }
                }
            }
        }
        Ok(())
    }

    /// Gives `node` the next row, with lines to its parents not placed yet. In `Mine` a
    /// commit that is not the person's gets no row: it only counts as placed, so a child
    /// taken after it finds the order wrong as in `All`. A row's lines then go only to
    /// parents that are the person's.
    fn place(&mut self, node: u32) -> crate::Result<()> {
        let Some(commit) = self.pending.remove(&node) else {
            return Ok(());
        };
        let first_parent = commit.parent_nodes.first().copied();
        let line = self.lines.line(node, first_parent);
        if !self.shown[commit.author as usize] {
            self.status[node as usize] = Status::Placed;
            self.hidden.push(commit.oid);
            return Ok(());
        }
        let mine = self.scope == GraphScope::Mine;
        let parents: Vec<u32> = commit
            .parent_nodes
            .into_iter()
            .filter(|&p| {
                self.status[p as usize] != Status::Placed
                    && (!mine
                        || self
                            .pending
                            .get(&p)
                            .is_some_and(|parent| self.shown[parent.author as usize]))
            })
            .collect();
        debug_assert!(
            !self.inexact,
            "no row is placed once the order is known to be wrong"
        );
        let first = parents.first().copied() == first_parent;
        self.lanes
            .place(
                node,
                &parents,
                first,
                commit.is_merge,
                line,
                &mut self.chunk.log,
            )
            .map_err(too_many_lanes)?;
        self.status[node as usize] = Status::Placed;
        let chunk = &mut self.chunk;
        chunk.oids.push(commit.oid);
        chunk.times.push(commit.time);
        chunk.authors.push(commit.author);
        chunk.messages.extend_from_slice(&commit.message);
        chunk.message_ends.push(chunk.messages.len());
        self.placed += 1;
        Ok(())
    }
}

/// The commit the upstream of local branch `branch` points at, as push and pull read the
/// upstream (validated as [`validated`](crate::read::upstream::validated) does):
/// `refs/heads/NAME` for an upstream in this repository (`branch.<name>.remote` is `.`),
/// otherwise the remote branch's remote-tracking reference ([`tracking_ref`]). `None` when
/// no valid upstream is configured (a short or repeated `merge` value, a remote not
/// listed, a value that is not UTF-8), the reference does not exist, or anything on the
/// way fails.
///
/// [`tracking_ref`]: crate::write::remote_ops::tracking_ref
pub(super) fn upstream_of(
    gix: &gix::Repository,
    branch: &gix::refs::FullNameRef,
) -> Option<ObjectId> {
    use crate::read::upstream::Upstream;
    let short = branch.shorten().to_str().ok()?;
    let name = match crate::read::upstream::validated(gix, short)? {
        Upstream::Local { branch } => format!("refs/heads/{branch}"),
        Upstream::Remote { remote, branch } => {
            crate::write::remote_ops::tracking_ref(gix, &remote, &format!("refs/heads/{branch}"))
        }
    };
    let mut reference = gix.try_find_reference(name.as_str()).ok()??;
    Some(reference.peel_to_id().ok()?.detach())
}

/// Why a commit could not be reached.
enum Reach {
    /// The object is not in the repository.
    Missing,
    /// The object is there and is not a commit.
    NotACommit,
    /// Reading or parsing the object failed.
    Failed(CoreError),
}

/// What [`Walk::decode`] reads besides parents and message.
struct Header {
    /// Committer time.
    committed: i64,
    /// The author, as a number into the people met.
    author: u32,
    /// Author time.
    time: i64,
    /// Whether the commit object names more than one parent.
    is_merge: bool,
}

/// Every commit the exact walk has taken, in the order taken: the columns the store
/// keeps, plus what ordering needs until it is done.
#[derive(Default)]
struct Reached {
    /// Each commit's id; becomes the store's column.
    oids: Column<ObjectId>,
    /// Each commit's author time; becomes the store's column.
    times: Column<i64>,
    /// Each commit's author number; becomes the store's column.
    authors: Column<u32>,
    /// Each commit's raw message (empty for one `Mine` hides); becomes the store's column.
    messages: Packed<u8>,
    /// Each commit's committer time as read, for the order only.
    committed: Column<i64>,
    /// Whether each commit is a merge, for placing the rows (the log keeps it).
    merges: Column<bool>,
}

/// The exact order: a commit once all its children are placed, the newest committer
/// time first, then the lowest node. A parent numbered past the last node is not loaded:
/// it is never placed, and its line stays open below the last row. Places each in
/// `lanes`, writing `Log` rows, and returns them with the node of each row. With `shown`,
/// every node is ordered but only those it marks get rows, with lines only to the parents
/// it marks, loaded or not (a number it does not reach counts as marked); a row whose
/// first parent is left out is placed as such. Stops at the first commit it cannot
/// place; the rows before it are returned. `None` if `stop` asked it to stop.
fn lay_out_exact(
    parents: &Packed<u32>,
    committed: &Column<i64>,
    merges: &Column<bool>,
    shown: Option<&[bool]>,
    lanes: &mut Lanes,
    lines: &mut Lines,
    stop: impl Fn() -> bool,
) -> Option<(Log, Vec<u32>, Result<(), TooManyLanes>)> {
    let count = parents.len();
    let mut children = vec![0u32; count];
    for node in 0..count {
        for &parent in parents.get(node) {
            if let Some(c) = children.get_mut(parent as usize) {
                *c += 1;
            }
        }
    }
    let mut ready: BinaryHeap<(i64, Reverse<u32>)> = (0..count)
        .filter(|&n| children[n] == 0)
        .map(|n| (committed[n], Reverse(n as u32)))
        .collect();
    let rows = shown.map_or(count, |s| s.iter().filter(|&&own| own).count());
    let mut order = Vec::with_capacity(rows);
    let mut log = Log::default();
    let mut own_parents = Vec::new();
    while let Some((_, Reverse(node))) = ready.pop() {
        if stop() {
            return None;
        }
        let n = node as usize;
        let line = lines.row_line(node);
        let placed = match shown {
            None => Some(lanes.place(node, parents.get(n), true, merges[n], line, &mut log)),
            Some(shown) if shown[n] => {
                own_parents.clear();
                own_parents.extend(
                    parents
                        .get(n)
                        .iter()
                        .filter(|&&p| shown.get(p as usize).is_none_or(|&own| own)),
                );
                let first = own_parents.first() == parents.get(n).first();
                Some(lanes.place(node, &own_parents, first, merges[n], line, &mut log))
            }
            Some(_) => None,
        };
        match placed {
            Some(Err(e)) => return Some((log, order, Err(e))),
            Some(Ok(())) => order.push(node),
            None => {}
        }
        for &parent in parents.get(n) {
            let Some(c) = children.get_mut(parent as usize) else {
                continue;
            };
            *c -= 1;
            if *c == 0 {
                ready.push((committed[parent as usize], Reverse(parent)));
            }
        }
    }
    Some((log, order, Ok(())))
}

/// The error a walk ends with when the lanes run out.
fn too_many_lanes(_: TooManyLanes) -> CoreError {
    CoreError::new(
        ErrorKind::Internal,
        "The history has more branches side by side than the graph can draw.",
    )
}

/// The error for a commit whose parent `parent` is an object that is not a commit.
fn not_a_commit(child: ObjectId, parent: ObjectId) -> CoreError {
    CoreError::new(
        ErrorKind::Io,
        format!("Commit {child} names {parent} as a parent, which is not a commit."),
    )
}

/// The error for commit `id` missing from the repository.
fn missing(id: ObjectId) -> CoreError {
    CoreError::new(
        ErrorKind::Io,
        format!("Commit {id} is missing from the repository; the history shown stops at it."),
    )
}

/// The number of the person `name <email>`, adding them to `new` the first time.
fn intern(
    (people, key, new): (&mut HashMap<Vec<u8>, u32>, &mut Vec<u8>, &mut Vec<Person>),
    name: &gix::bstr::BStr,
    email: &gix::bstr::BStr,
) -> u32 {
    key.clear();
    key.extend_from_slice(name);
    key.push(0);
    key.extend_from_slice(email);
    if let Some(&n) = people.get(key.as_slice()) {
        return n;
    }
    let n = people.len() as u32;
    people.insert(key.clone(), n);
    new.push(Person {
        name: name.to_str_lossy().into(),
        email: email.to_str_lossy().into(),
    });
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A walk that cannot start: the store is complete with its error, and the listener is
    /// told so once, as a walk's last call would be (a Refs refresh waits for that call).
    #[test]
    fn a_walk_that_cannot_start_reports_complete_once() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"], 1_700_000_000);
        git(
            dir.path(),
            &["commit", "-q", "--allow-empty", "-m", "a"],
            1_700_000_000,
        );
        let repo = Repo::open(dir.path()).unwrap();
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = calls.clone();
        let store = GraphStore::spawn_with(
            &repo,
            Mode::Streaming,
            GraphOptions::all(100),
            move |len| seen.lock().unwrap().push(len),
            |_walk| Err(std::io::Error::other("no threads")),
        );
        assert!(store.len().complete);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(calls[0].complete);
    }

    /// B266: a search holds the read lock for one slice at a time, so the walk can take
    /// the write lock between two slices.
    #[test]
    fn a_write_lock_can_be_taken_between_two_slices_of_a_search() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"], 1_700_000_000);
        let n = 2 * search::SLICE + 100;
        let mut stream = String::new();
        for i in 0..n {
            let message = format!("fix {i}\n");
            stream.push_str(&format!(
                "commit refs/heads/main\ncommitter T <t@example.com> {} +0000\ndata {}\n{message}\n",
                1_700_000_000 + i,
                message.len()
            ));
        }
        let mut child = std::process::Command::new("git")
            .args(["fast-import", "--quiet"])
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), stream.as_bytes()).unwrap();
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        let repo = Repo::open(dir.path()).unwrap();
        let store = GraphStore::start(&repo, GraphOptions::all(100_000), |_| {});
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !store.len().complete {
            assert!(
                std::time::Instant::now() < deadline,
                "graph did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(store.len().known as usize, n);
        let between = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = between.clone();
        BETWEEN_SLICES.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |shared: &Shared| {
                assert!(
                    shared.data.try_write().is_ok(),
                    "the read lock is still held"
                );
                seen.fetch_add(1, Ordering::SeqCst);
            }));
        });
        let found = store.search_capped("fix", usize::MAX);
        BETWEEN_SLICES.with(|hook| *hook.borrow_mut() = None);
        assert_eq!(found.rows.len(), n);
        assert_eq!(
            between.load(Ordering::SeqCst),
            3,
            "three slices, a free lock after each"
        );
    }

    /// Runs `git args` in `dir` with a fixed identity and both dates at `seconds`.
    fn git(dir: &std::path::Path, args: &[&str], seconds: i64) {
        let date = format!("{seconds} +0000");
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn the_exact_walk_keeps_the_rows_before_the_lane_limit() {
        // Three branches of two commits each off one root: their newest commits come
        // first and keep three lanes busy; two are allowed.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let t = 1_600_000_000;
        git(path, &["init", "-q"], t);
        git(path, &["commit", "-q", "--allow-empty", "-m", "root"], t);
        for (name, at) in [("b1", 100), ("b2", 200), ("b3", 300)] {
            git(path, &["checkout", "-q", "-b", name, "main"], t);
            let older = format!("{name} older");
            git(
                path,
                &["commit", "-q", "--allow-empty", "-m", &older],
                t + at / 10,
            );
            git(path, &["commit", "-q", "--allow-empty", "-m", name], t + at);
        }
        let shared = Arc::new(Shared {
            data: RwLock::new(Data::default()),
            stop: AtomicBool::new(false),
        });
        let mut lanes = Lanes::default();
        lanes.limit = Some(2);
        run_with(
            &Repo::open(path).unwrap(),
            &shared,
            Mode::Exact,
            &GraphOptions::all(100),
            |_| {},
            lanes,
        );
        let store = GraphStore {
            shared,
            walker: None,
            scope: GraphScope::All,
        };
        assert_eq!(
            store.len(),
            GraphLen {
                known: 2,
                complete: true,
                truncated: false,
            }
        );
        let summaries: Vec<String> = store.rows(0, 10).into_iter().map(|r| r.summary).collect();
        assert_eq!(summaries, ["b3", "b2"]);
        let error = store.error().expect("the lane limit is reported");
        assert!(error.message.contains("side by side"), "{}", error.message);
        assert_eq!(store.index_of(&store.rows(1, 2)[0].oid), Some(1));
    }

    /// A report held back by the pacing is delivered once the interval has passed, when
    /// the walk goes quiet; the last report still comes last.
    #[test]
    fn a_report_held_back_is_delivered_after_a_quiet_stretch() {
        let shared = Shared {
            data: RwLock::new(Data::default()),
            stop: AtomicBool::new(false),
        };
        let seen = std::sync::Mutex::new(Vec::<u32>::new());
        let len = |known| GraphLen {
            known,
            complete: false,
            truncated: false,
        };
        let trail = Trail::new(|l: GraphLen| seen.lock().unwrap().push(l.known));
        std::thread::scope(|scope| {
            let mut reporter = Reporter::new(&shared, &trail, scope);
            reporter.progress(len(1));
            reporter.progress(len(2));
            reporter.progress(len(3));
            // A quiet stretch: no report for three intervals.
            std::thread::sleep(REPORT_EVERY * 3);
            assert_eq!(*seen.lock().unwrap(), [1, 3], "the held report never came");
            // Past the interval: delivered at once; then one held, replaced by the last.
            reporter.progress(len(4));
            reporter.progress(len(5));
            reporter.finish(GraphLen {
                known: 6,
                complete: true,
                truncated: false,
            });
        });
        assert_eq!(*seen.lock().unwrap(), [1, 3, 4, 6]);
    }

    #[test]
    fn the_exact_layout_keeps_the_rows_before_a_commit_it_cannot_place() {
        // Node 0 is the tip; its parent, node 1, names more parents than a row can hold.
        let many = 0x8000u32;
        let mut parents = Packed::default();
        let mut committed = Column::default();
        let mut merges = Column::default();
        parents.push(&[1]);
        parents.push(&(2..2 + many).collect::<Vec<_>>());
        for node in 0..2 + many {
            if node >= 2 {
                parents.push(&[]);
            }
            committed.push(i64::from(1_000_000 - node));
            merges.push(node == 1);
        }
        let mut lanes = Lanes::default();
        let (log, order, placed) = lay_out_exact(
            &parents,
            &committed,
            &merges,
            None,
            &mut lanes,
            &mut Lines::default(),
            || false,
        )
        .unwrap();
        assert!(placed.is_err());
        assert_eq!(order, [0]);
        assert_eq!(log.len(), 1);
        assert_eq!(log.layout(0, 1).len(), 1);
    }
}

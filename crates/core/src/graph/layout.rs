//! Lane assignment, and the compact record it leaves behind.
//!
//! The walk places commits one at a time with [`Lanes::place`]. Each lane is either free
//! or carries a line down to the commit it is waiting for. A commit takes the leftmost lane
//! waiting for it (any other lanes waiting for it end there), or the leftmost free lane if
//! none is. Its first parent then continues in its lane, unless a lane already waits for
//! that parent; every other parent joins the lane already waiting for it or starts a new
//! line in the leftmost free lane, with a new colour. Lanes are reused as soon as a line
//! ends, so the number of lanes follows the number of branches alive at once.
//!
//! [`Lanes::reserve`] keeps the leftmost lanes for priority lines, lane `i` for line `i`.
//! A commit on line `i` takes lane `i` when that lane is free or waits for it, and its first
//! parent always continues there; any other lane waiting for it ends at it. When its first
//! parent is not among the parents it is given (hidden in `Mine`), nothing continues in
//! lane `i`: the lane stays free for the line's next commit shown. Every other commit, and
//! every new line, stays right of the reserved lanes.
//!
//! [`Log`] keeps only what each placement decided (a few 16-bit words per commit), plus the
//! lane colours every [`CHECKPOINT`] rows. [`Log::layout`] replays from the nearest
//! checkpoint to rebuild the edges of any range of rows.
//!
//! [`Column`] and [`Packed`] hold the store's per-row data in fixed blocks, so growing
//! never copies or over-allocates by more than one block.

use std::ops::Index;

use super::Edge;

/// Rows per storage block.
const BLOCK: usize = 4096;

/// An append-only column of values in blocks of [`BLOCK`].
pub(super) struct Column<T> {
    /// Full blocks, then the last one; each allocated at `BLOCK` values and never grown.
    blocks: Vec<Vec<T>>,
    /// Values pushed.
    len: usize,
}

impl<T> Default for Column<T> {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Column<T> {
    /// Values pushed.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Appends `value`, opening a new block when the last is full: no value is ever moved.
    pub fn push(&mut self, value: T) {
        if self.len.is_multiple_of(BLOCK) {
            self.blocks.push(Vec::with_capacity(BLOCK));
        }
        if let Some(block) = self.blocks.last_mut() {
            block.push(value);
            self.len += 1;
        }
    }

    /// Heap bytes held, counting every block at its full size.
    pub fn heap_bytes(&self) -> usize {
        self.blocks.len() * (BLOCK * size_of::<T>() + size_of::<Vec<T>>())
    }
}

impl<T> Index<usize> for Column<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T {
        &self.blocks[i / BLOCK][i % BLOCK]
    }
}

/// An append-only list of variable-length runs, one per row, kept per block of
/// [`BLOCK`] rows; a block's buffer is trimmed to size when the block is full.
pub(super) struct Packed<T> {
    /// Per block of `BLOCK` rows: every row's run, one after another.
    blocks: Vec<Vec<T>>,
    /// Where each row's run ends in its block.
    ends: Column<u32>,
}

impl<T> Default for Packed<T> {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            ends: Column::default(),
        }
    }
}

impl<T: Copy> Packed<T> {
    /// Rows pushed.
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Appends one row's `run`; the full block before a new one is trimmed to size first.
    pub fn push(&mut self, run: &[T]) {
        let row = self.ends.len();
        if row.is_multiple_of(BLOCK) {
            if let Some(full) = self.blocks.last_mut() {
                full.shrink_to_fit();
            }
            self.blocks.push(Vec::new());
        }
        if let Some(block) = self.blocks.last_mut() {
            block.extend_from_slice(run);
            self.ends.push(block.len() as u32);
        }
    }

    /// Row `row`'s run. `row` must be below `len`.
    pub fn get(&self, row: usize) -> &[T] {
        let block = &self.blocks[row / BLOCK];
        let start = match row % BLOCK {
            0 => 0,
            _ => self.ends[row - 1] as usize,
        };
        &block[start..self.ends[row] as usize]
    }

    /// Trims the last block to size, once nothing more will be pushed.
    pub fn shrink_to_fit(&mut self) {
        if let Some(last) = self.blocks.last_mut() {
            last.shrink_to_fit();
        }
    }

    /// Heap bytes held, by the blocks' capacity.
    pub fn heap_bytes(&self) -> usize {
        self.blocks
            .iter()
            .map(|b| b.capacity() * size_of::<T>() + size_of::<Vec<T>>())
            .sum::<usize>()
            + self.ends.heap_bytes()
    }
}

/// Rows between two snapshots of the lanes.
pub(super) const CHECKPOINT: usize = 256;

/// A free lane in a checkpoint and in the replayed state.
const FREE: u16 = u16::MAX;
/// Set in a row's parent count when the commit is a merge.
const MERGE: u16 = 0x8000;
/// How a parent's line leaves the commit: in the commit's lane, with its colour.
const CONTINUE: u16 = 0;
/// Into lane `k`, which already waits for the parent: `[JOIN, k]`.
const JOIN: u16 = 1;
/// Into lane `k`, a new line of colour `c`: `[NEW, k, c]`.
const NEW: u16 = 2;

/// The walk ran out of lanes (more than 65,534 lines alive at once).
#[derive(Debug)]
pub(super) struct TooManyLanes;

/// What every row keeps whatever its parents: four bytes.
#[derive(Clone, Copy)]
struct RowRecord {
    /// The lane the commit's dot sits in.
    lane: u16,
    /// Its line's colour number.
    color: u16,
}

/// Every placed row's decisions. Each row's `ops` words are
/// `[n, ended lanes × n, parents | MERGE, (CONTINUE | JOIN k | NEW k c) × parents]`.
#[derive(Default)]
pub(super) struct Log {
    /// Per row: its lane and colour.
    rows: Column<RowRecord>,
    /// Per row: its words, as above.
    ops: Packed<u16>,
    /// Checkpoint `i`: the lane colours (or `FREE`) at the top of row `i * CHECKPOINT`.
    checkpoints: Packed<u16>,
}

/// One row's lane, colour and lines, as [`Log::layout`] rebuilds them.
pub(super) struct Placed {
    /// The lane the commit's dot sits in.
    pub lane: u16,
    /// Its line's colour number.
    pub color: u16,
    /// Whether the commit has more than one parent.
    pub is_merge: bool,
    /// The lines toward the next row, as `GraphRow::edges` orders them.
    pub edges: Vec<Edge>,
}

/// How one parent's line leaves a row, decoded from its words.
enum Out {
    /// In the commit's own lane, in its colour.
    Continue,
    /// Into this lane, which already waits for the parent.
    Join(u16),
    /// Into this lane (the first number), a new line of this colour (the second).
    New(u16, u16),
}

/// One row's words, split.
struct Ops<'a> {
    /// Lanes that waited for this commit and end at it.
    ended: &'a [u16],
    /// Whether the commit has more than one parent.
    is_merge: bool,
    /// How many parents have a line from this row (in `Mine`, the hidden first parent has
    /// none).
    parents: usize,
    /// The parents' words, `CONTINUE`, `JOIN k` or `NEW k c` each.
    outs: &'a [u16],
}

impl Ops<'_> {
    /// Each parent's line, in parent order; stops early at a malformed word.
    fn outs(&self) -> impl Iterator<Item = Out> + '_ {
        let mut words = self.outs;
        (0..self.parents).map_while(move |_| {
            let (out, used) = match *words {
                [CONTINUE, ..] => (Out::Continue, 1),
                [JOIN, k, ..] => (Out::Join(k), 2),
                [NEW, k, c, ..] => (Out::New(k, c), 3),
                _ => return None,
            };
            words = &words[used..];
            Some(out)
        })
    }
}

impl Log {
    /// Rows placed.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Moves every row of `chunk` (placed by the same [`Lanes`]) onto the end of this log.
    pub fn append(&mut self, chunk: &mut Log) {
        for row in 0..chunk.rows.len() {
            self.rows.push(chunk.rows[row]);
            self.ops.push(chunk.ops.get(row));
        }
        for checkpoint in 0..chunk.checkpoints.len() {
            self.checkpoints.push(chunk.checkpoints.get(checkpoint));
        }
        *chunk = Log::default();
    }

    /// Trims the last blocks to size once the walk has ended.
    pub fn shrink_to_fit(&mut self) {
        self.ops.shrink_to_fit();
        self.checkpoints.shrink_to_fit();
    }

    /// Heap bytes held.
    pub fn heap_bytes(&self) -> usize {
        self.rows.heap_bytes() + self.ops.heap_bytes() + self.checkpoints.heap_bytes()
    }

    /// The colour of row `row`'s line.
    pub fn color(&self, row: usize) -> u16 {
        self.rows[row].color
    }

    /// Whether row `row`'s commit has more than one parent.
    pub fn is_merge(&self, row: usize) -> bool {
        self.ops_of(row).is_merge
    }

    /// Row `row`'s words, split into their parts. Reads only that row.
    fn ops_of(&self, row: usize) -> Ops<'_> {
        let words = self.ops.get(row);
        let ended = usize::from(words[0]);
        let header = words[1 + ended];
        Ops {
            ended: &words[1..1 + ended],
            is_merge: header & MERGE != 0,
            parents: usize::from(header & !MERGE),
            outs: &words[2 + ended..],
        }
    }

    /// Lanes, colours and edges of rows `start..end`. The edges of the last row placed
    /// assume nothing comes after it: only ask for it once the walk is over.
    pub fn layout(&self, start: usize, end: usize) -> Vec<Placed> {
        let end = end.min(self.rows.len());
        if start >= end {
            return Vec::new();
        }
        let first = start - start % CHECKPOINT;
        let mut lanes = self.checkpoints.get(first / CHECKPOINT).to_vec();
        let set = |lanes: &mut Vec<u16>, lane: u16, color: u16| {
            let lane = usize::from(lane);
            if lane >= lanes.len() {
                lanes.resize(lane + 1, FREE);
            }
            lanes[lane] = color;
        };
        let mut out = Vec::with_capacity(end - start);
        for row in first..end {
            let RowRecord { lane, color, .. } = self.rows[row];
            let ops = self.ops_of(row);
            set(&mut lanes, lane, FREE);
            for &ended in ops.ended {
                set(&mut lanes, ended, FREE);
            }
            for parent in ops.outs() {
                match parent {
                    Out::Continue => set(&mut lanes, lane, color),
                    Out::New(k, c) => set(&mut lanes, k, c),
                    Out::Join(_) => {}
                }
            }
            if row < start {
                continue;
            }
            // Lines waiting for the next commit bend into its lane; the rest go straight on.
            let next = (row + 1 < self.rows.len()).then(|| (self.rows[row + 1].lane, row + 1));
            let next = next.map(|(lane, r)| (lane, self.ops_of(r).ended));
            let target = |k: u16| match next {
                Some((next_lane, ended)) if k == next_lane || ended.contains(&k) => next_lane,
                _ => k,
            };
            let mut edges = Vec::new();
            let mut own: Vec<u16> = Vec::new();
            for parent in ops.outs() {
                let (k, c) = match parent {
                    Out::Continue => (lane, color),
                    Out::New(k, c) => (k, c),
                    Out::Join(k) => (k, lanes.get(usize::from(k)).copied().unwrap_or(color)),
                };
                if !matches!(parent, Out::Join(_)) {
                    own.push(k);
                }
                edges.push(Edge {
                    from: lane,
                    to: target(k),
                    color: c,
                });
            }
            for (k, &c) in lanes.iter().enumerate() {
                let k = k as u16;
                if c != FREE && !own.contains(&k) {
                    edges.push(Edge {
                        from: k,
                        to: target(k),
                        color: c,
                    });
                }
            }
            out.push(Placed {
                lane,
                color,
                is_merge: ops.is_merge,
                edges,
            });
        }
        out
    }
}

/// The walk's view of the lanes: which commit each one waits for.
#[derive(Default)]
pub(super) struct Lanes {
    /// Per lane: the commit (walk node number) it waits for, and its line's colour.
    slots: Vec<Option<(u32, u16)>>,
    /// The colour the next new line takes; colours count up, wrapping past `u16::MAX`.
    next_color: u16,
    /// Rows placed so far: a checkpoint is written every `CHECKPOINT` of them.
    placed: usize,
    /// Lanes `0..reserved` are kept for priority lines.
    reserved: usize,
    /// Scratch: the lanes ending at the row being placed, reused for every row.
    ended: Vec<u16>,
    /// Scratch: a checkpoint's or a row's words before they go to the log, reused for every
    /// row.
    words: Vec<u16>,
    /// Lanes allowed, lowered by tests to reach the limit with a small history.
    #[cfg(test)]
    pub limit: Option<usize>,
}

impl Lanes {
    /// Keeps lanes `0..lanes` for priority lines: lane `i` only ever holds line `i`, in
    /// colour `i`. Called before the first [`Lanes::place`].
    pub fn reserve(&mut self, lanes: usize) {
        debug_assert_eq!(
            self.placed, 0,
            "lanes are reserved before any row is placed"
        );
        self.reserved = lanes;
        if self.slots.len() < lanes {
            self.slots.resize(lanes, None);
        }
        self.next_color = lanes as u16;
    }

    /// Places commit `node` in the next row, with lines to `parents` (walk node numbers,
    /// none of them placed yet), and records the decisions in `log`. `first` says whether
    /// `parents[0]` is the commit's first parent (in `Mine` that parent may be hidden, and
    /// left out of `parents`). `line` is the priority line the commit is on; it counts only
    /// when that line's lane is reserved and free or waiting for `node`, else the commit is
    /// placed as on no line. A commit on a line without its first parent leaves its lane
    /// free for the line's next commit shown: every parent listed joins or opens a lane
    /// right of the reserved ones.
    pub fn place(
        &mut self,
        node: u32,
        parents: &[u32],
        first: bool,
        is_merge: bool,
        line: Option<u16>,
        log: &mut Log,
    ) -> Result<(), TooManyLanes> {
        if parents.len() >= usize::from(MERGE) {
            return Err(TooManyLanes);
        }
        if self.placed.is_multiple_of(CHECKPOINT) {
            self.words.clear();
            self.words
                .extend(self.slots.iter().map(|s| s.map_or(FREE, |(_, c)| c)));
            log.checkpoints.push(&self.words);
        }

        let line = line.map(usize::from).filter(|&i| {
            i < self.reserved && self.slots[i].is_none_or(|(waiting, _)| waiting == node)
        });
        self.ended.clear();
        let mut mine = None;
        for (k, slot) in self.slots.iter_mut().enumerate() {
            if let Some((waiting, color)) = *slot
                && waiting == node
            {
                let takes = match line {
                    Some(i) => k == i,
                    None => k >= self.reserved && mine.is_none(),
                };
                if takes {
                    mine = Some((k, color));
                } else {
                    self.ended.push(k as u16);
                }
                *slot = None;
            }
        }
        let (lane, color) = match (mine, line) {
            (Some(found), _) => found,
            (None, Some(i)) => (i, i as u16),
            (None, None) => (self.free_lane()?, self.new_color()),
        };

        let ops = &mut self.words;
        ops.clear();
        ops.push(self.ended.len() as u16);
        ops.extend(&self.ended);
        ops.push(parents.len() as u16 | if is_merge { MERGE } else { 0 });
        // A commit on no line continues `parents[0]` in its lane, first parent or not, as
        // without priority branches.
        let continues = first || line.is_none();
        for (i, &parent) in parents.iter().enumerate() {
            // A priority line's first parent stays in its lane even when another waits for it.
            let waiting = match (i, line) {
                (0, Some(_)) if first => None,
                _ => self
                    .slots
                    .iter()
                    .position(|s| matches!(s, Some((n, _)) if *n == parent)),
            };
            if let Some(k) = waiting {
                self.words.extend([JOIN, k as u16]);
            } else if i == 0 && continues {
                self.slots[lane] = Some((parent, color));
                self.words.push(CONTINUE);
            } else {
                let k = self.free_lane()?;
                let c = self.new_color();
                self.slots[k] = Some((parent, c));
                self.words.extend([NEW, k as u16, c]);
            }
        }
        while self.slots.len() > self.reserved && matches!(self.slots.last(), Some(None)) {
            self.slots.pop();
        }
        log.ops.push(&self.words);
        log.rows.push(RowRecord {
            lane: lane as u16,
            color,
        });
        self.placed += 1;
        Ok(())
    }

    /// The leftmost free lane right of the reserved ones, added on the right if every
    /// such lane is busy.
    fn free_lane(&mut self) -> Result<usize, TooManyLanes> {
        if let Some(k) = self.slots[self.reserved..].iter().position(Option::is_none) {
            return Ok(self.reserved + k);
        }
        #[cfg(test)]
        let max = self.limit.unwrap_or(usize::from(FREE));
        #[cfg(not(test))]
        let max = usize::from(FREE);
        if self.slots.len() >= max {
            return Err(TooManyLanes);
        }
        self.slots.push(None);
        Ok(self.slots.len() - 1)
    }

    /// The next colour number, for a line that starts.
    fn new_color(&mut self) -> u16 {
        let color = self.next_color;
        self.next_color = self.next_color.wrapping_add(1);
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places `commits` (node, parents, priority line) after keeping `reserved` lanes.
    fn layout(reserved: usize, commits: &[(u32, &[u32], Option<u16>)]) -> Vec<Placed> {
        let mut lanes = Lanes::default();
        lanes.reserve(reserved);
        let mut log = Log::default();
        for &(node, parents, line) in commits {
            lanes
                .place(node, parents, true, parents.len() > 1, line, &mut log)
                .unwrap();
        }
        log.layout(0, log.len())
    }

    fn lines(row: &Placed) -> Vec<(u16, u16)> {
        row.edges.iter().map(|e| (e.from, e.to)).collect()
    }

    #[test]
    fn a_merge_opens_a_lane_that_closes_at_the_merged_commit() {
        // 0 merges 1 and 2; 1 → 3; 2 → 3.
        let rows = layout(
            0,
            &[
                (0, &[1, 2], None),
                (1, &[3], None),
                (2, &[3], None),
                (3, &[], None),
            ],
        );
        assert_eq!(lines(&rows[0]), [(0, 0), (0, 1)]);
        assert_eq!(rows[1].lane, 0);
        assert_eq!(lines(&rows[1]), [(0, 0), (1, 1)]);
        // 2 sits in lane 1; its parent 3 is already waited for in lane 0.
        assert_eq!(rows[2].lane, 1);
        assert_eq!(lines(&rows[2]), [(1, 0), (0, 0)]);
        assert_eq!(rows[3].lane, 0);
        assert!(rows[3].edges.is_empty());
    }

    #[test]
    fn lines_waiting_for_one_commit_converge_on_it() {
        // Two tips whose first parent is the same commit.
        let rows = layout(0, &[(0, &[2], None), (1, &[2], None), (2, &[], None)]);
        assert_eq!(rows[1].lane, 1);
        assert_eq!(lines(&rows[1]), [(1, 0), (0, 0)]);
        assert_eq!(rows[2].lane, 0);
    }

    #[test]
    fn layout_from_a_checkpoint_matches_layout_from_the_start() {
        let mut commits: Vec<(u32, Vec<u32>)> = Vec::new();
        for i in 0..1000u32 {
            let parents = if i % 7 == 0 {
                vec![i + 1, i + 3]
            } else {
                vec![i + 1]
            };
            commits.push((i, parents));
        }
        commits.push((1000, vec![]));
        let mut lanes = Lanes::default();
        let mut log = Log::default();
        for (node, parents) in &commits {
            let parents: Vec<u32> = parents.iter().copied().filter(|&p| p <= 1000).collect();
            lanes
                .place(*node, &parents, true, parents.len() > 1, None, &mut log)
                .unwrap();
        }
        let whole = log.layout(0, log.len());
        let part = log.layout(600, 700);
        for (a, b) in whole[600..700].iter().zip(&part) {
            assert_eq!((a.lane, a.color, &a.edges), (b.lane, b.color, &b.edges));
        }
    }

    #[test]
    fn a_priority_commit_takes_its_lane_under_a_newer_ordinary_commit() {
        // 0: a feature's tip, newer. 1: main's tip. Both have parent 2, on main's line.
        let rows = layout(1, &[(0, &[2], None), (1, &[2], Some(0)), (2, &[], Some(0))]);
        assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [1, 0, 0]);
        assert_eq!(lines(&rows[0]), [(1, 1)]);
        // Main's line goes straight on; the feature's bends into lane 0 at commit 2.
        assert_eq!(lines(&rows[1]), [(0, 0), (1, 0)]);
        assert_eq!([rows[1].color, rows[2].color], [0, 0]);
        assert_ne!(rows[0].color, 0);
    }

    #[test]
    fn a_second_line_bends_into_the_first_where_they_meet() {
        // 0: develop's tip (line 1). 1: main's tip (line 0). 2: on main's line, parent of both.
        let rows = layout(
            2,
            &[(0, &[2], Some(1)), (1, &[2], Some(0)), (2, &[], Some(0))],
        );
        assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [1, 0, 0]);
        assert_eq!(lines(&rows[0]), [(1, 1)]);
        assert_eq!(lines(&rows[1]), [(0, 0), (1, 0)]);
        assert_eq!([rows[0].color, rows[1].color], [1, 0]);
    }

    #[test]
    fn an_ordinary_line_never_takes_a_reserved_lane() {
        // Nothing is on a priority line: both reserved lanes stay empty.
        let rows = layout(
            2,
            &[
                (0, &[1, 2], None),
                (1, &[3], None),
                (2, &[3], None),
                (3, &[], None),
            ],
        );
        assert!(rows.iter().all(|r| r.lane >= 2));
        assert!(
            rows.iter()
                .flat_map(|r| &r.edges)
                .all(|e| e.from >= 2 && e.to >= 2)
        );
        assert!(rows.iter().all(|r| r.color >= 2));
    }

    #[test]
    fn a_merge_into_a_priority_line_opens_its_lane_right_of_the_reserved_ones() {
        // 0: a merge on main's line of 1 (main) and 2 (a release's tip).
        let rows = layout(
            2,
            &[(0, &[1, 2], Some(0)), (2, &[1], None), (1, &[], Some(0))],
        );
        assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [0, 2, 0]);
        assert_eq!(lines(&rows[0]), [(0, 0), (0, 2)]);
    }

    #[test]
    fn a_line_whose_lane_is_taken_is_placed_as_an_ordinary_commit() {
        // Lane 0 waits for 2; commit 1 claims line 0 too.
        let rows = layout(
            1,
            &[(0, &[2], Some(0)), (1, &[], Some(0)), (2, &[], Some(0))],
        );
        assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [0, 1, 0]);
    }

    #[test]
    fn an_ordinary_commit_only_a_reserved_lane_waits_for_moves_right_of_it() {
        // 0: on line 0, parent 1. 1: placed as on no line (its line ran out).
        let rows = layout(1, &[(0, &[1], Some(0)), (1, &[], None)]);
        assert_eq!(rows[0].lane, 0);
        assert!(rows[1].lane >= 1, "lane {}", rows[1].lane);
        // The reserved lane ends at 1: its line bends into 1's lane.
        assert_eq!(lines(&rows[0]), [(0, rows[1].lane)]);
    }

    #[test]
    fn a_line_commit_without_its_first_parent_keeps_its_lane_for_the_line() {
        // In `Mine`: 0 is on line 0 and merges a hidden first parent and 2, the only parent
        // listed. 1 is the line's next shown commit; 2 is ordinary; 3, on the line, is the
        // parent of 1 and 2.
        let mut lanes = Lanes::default();
        lanes.reserve(1);
        let mut log = Log::default();
        lanes
            .place(0, &[2], false, true, Some(0), &mut log)
            .unwrap();
        lanes
            .place(1, &[3], true, false, Some(0), &mut log)
            .unwrap();
        lanes.place(2, &[3], true, false, None, &mut log).unwrap();
        lanes.place(3, &[], true, false, Some(0), &mut log).unwrap();
        let rows = log.layout(0, log.len());
        assert_eq!(
            rows.iter().map(|r| r.lane).collect::<Vec<_>>(),
            [0, 0, 1, 0]
        );
        // 2's line opens right of the reserved lane; lane 0 waits for nothing until 1.
        assert_eq!(lines(&rows[0]), [(0, 1)]);
        assert_eq!(lines(&rows[1]), [(0, 0), (1, 1)]);
        assert_eq!(lines(&rows[2]), [(1, 0), (0, 0)]);
        assert_eq!([rows[0].color, rows[1].color, rows[3].color], [0, 0, 0]);
        assert_ne!(rows[2].color, 0);
    }

    #[test]
    fn reserved_lanes_survive_a_checkpoint() {
        // As `layout_from_a_checkpoint_matches_layout_from_the_start`, with 2 reserved lanes,
        // every third commit on line 0 and every fifteenth without its first parent.
        let mut lanes = Lanes::default();
        lanes.reserve(2);
        let mut log = Log::default();
        for i in 0..=1000u32 {
            let parents: Vec<u32> = match i {
                1000 => vec![],
                _ if i % 7 == 0 => vec![i + 1, i + 3],
                _ => vec![i + 1],
            };
            let parents: Vec<u32> = parents.into_iter().filter(|&p| p <= 1000).collect();
            let line = i.is_multiple_of(3).then_some(0);
            // Now and then a line commit whose first parent is hidden, as in `Mine`.
            let first = !i.is_multiple_of(15);
            lanes
                .place(i, &parents, first, parents.len() > 1, line, &mut log)
                .unwrap();
        }
        let whole = log.layout(0, log.len());
        let part = log.layout(600, 700);
        assert_eq!(part.len(), 100);
        for (a, b) in whole[600..700].iter().zip(&part) {
            assert_eq!((a.lane, a.color, &a.edges), (b.lane, b.color, &b.edges));
        }
    }
}

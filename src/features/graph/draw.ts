/**
 * Draws the visible rows of the commit graph on one canvas, in columns from the left: the
 * branch column (the row's reference labels, joined to its dot by a line in its lane's
 * colour), the graph column (lanes, a band per row from its dot to the column's edge,
 * commit dots), then a bar in the lane's colour where the message starts, the summary, the
 * author and the date. Every colour comes from the theme's CSS variables; every piece of
 * repository text is drawn with `fillText` through `oneLine`, applied where the text is made
 * or remembered, not per frame (among them `labelText`, `TextFitter.fit`, `currentBranch`, and
 * the ghost's pill text in `ghost/ghostText.ts`), and cut to fit by measuring, never by markup.
 *
 * A ghost (what an action about to be chosen would do) adds dashed marks in the accent
 * colour on rows in view: a pill before one row's own labels, and a ring around each
 * parent's dot with a line to it from the top of lane 0. With no ghost a frame does one
 * null check, one integer compare per row in view, and allocates no marks.
 */
import type { GraphRow, RefKind, RefLabel } from "../../ipc/bindings";
import type { GhostMarks } from "../ghost/ghostText";
import { oneLine } from "../oplog/text";
import type { HostKind } from "../remotes/host";
import { drawHostMark, drawLocalMark, drawMarks, foldedOnRow, LOCAL_ROOM, MARK_GAP, MARK_SIZE, marksOf, marksRoom, REMOTE_ROOM, remoteKind, type BranchMarks, type PillMarks } from "./remoteMarks";

/** Height of one row, in CSS pixels. */
export const ROW_HEIGHT = 28;
/** Horizontal distance between lanes. */
export const LANE_WIDTH = 14;
/** The graph column never takes more than this share of what the branch column leaves. */
const MAX_GRAPH_SHARE = 0.4;
/**
 * The graph column's least width, whatever the lanes seen: its caption stays whole and a
 * band shows in a straight history. The share above still wins in a narrow graph.
 */
export const GRAPH_MIN = 56;
/** A commit dot's radius; a merge's ring is half a pixel wider. */
export const DOT_RADIUS = 4.5;
/** The author's column's width; an author's name is cut to it. */
export const AUTHOR_WIDTH = 140;
/** The date's column's width, at the right edge. */
export const DATE_WIDTH = 84;
/** The padding at the columns' edges: before the first pill, around the message, author and date. */
export const PAD = 8;
/** The x of lane 0's dots from the graph column's left edge; the working row's ring stands there too. */
export const LANE_0_X = PAD + LANE_WIDTH / 2;
/** The branch column's width: its least, its most, and a new tab's. */
export const REFS_MIN = 80;
/** The branch column's most width. */
export const REFS_MAX = 360;
/** The branch column's width in a new tab. */
export const REFS_DEFAULT = 160;
/** A row's band, from its dot to the graph column's edge, is its lane's colour at this opacity. */
const BAND_ALPHA = 0.16;
/** The bar in the lane's colour where the message column starts. */
export const BAR_WIDTH = 2;
/** Author and date are drawn only while the subject keeps at least this much room. */
const SUBJECT_MIN = 120;
/** `+0`…`+99`, built once: the count of labels left out of the branch column. */
const COUNTS = Array.from({ length: 100 }, (_, n) => `+${n}`);
/** The count's text for `n` labels left out, from `COUNTS`; 100 and more show as `+99`. */
const countText = (n: number) => COUNTS[Math.min(n, 99)];
/** A pill's height in the row; round ends, a tag's corners square. */
export const PILL_HEIGHT = 18;
/** A ghost's marks: dashed, 4 on and 3 off. */
const GHOST_DASH = [4, 3];
/** Solid lines again after a ghost's dashes; one array, not one per frame. */
const NO_DASH: number[] = [];
/** The accent bar at a selected row's left edge, in CSS px. */
const SELECTED_BAR = 2;
/** Text longer than this is cut before it is measured; nothing longer fits a row. */
const TEXT_CAP = 400;

/** The colours and font a frame draws with, read from the theme's CSS variables (`readTheme`), never per frame. */
export type Theme = {
  /** The page's background: a merge dot's fill, a filled pill's text. */
  bg: string;
  /** The main text colour: summaries, tags. */
  fg: string;
  /** The muted text colour: author, date, the count, remote pills' text. */
  muted: string;
  /** The accent: the selection bar, HEAD's pill, a ghost's marks, a drag target's ring. */
  accent: string;
  /** A selected row's fill. */
  selection: string;
  /** The lane palette (`--mg-lane-0`, `--mg-lane-1`, …); a lane's colour number is taken modulo its length. */
  lanes: string[];
  /** The canvas font: 13 px in the scroller's font family. */
  font: string;
};

/** Reads the theme's colours from the CSS variables on `root`. */
export function readTheme(root: Element, fontFamily: string): Theme {
  const style = getComputedStyle(root);
  const v = (name: string) => style.getPropertyValue(name).trim();
  const lanes: string[] = [];
  for (let i = 0; ; i++) {
    const colour = v(`--mg-lane-${i}`);
    if (!colour) break;
    lanes.push(colour);
  }
  return {
    bg: v("--mg-bg"),
    fg: v("--mg-fg"),
    muted: v("--mg-fg-muted"),
    accent: v("--mg-accent"),
    selection: v("--mg-selection"),
    lanes: lanes.length ? lanes : [v("--mg-fg")],
    font: `13px ${fontFamily}`,
  };
}

/** Everything one frame draws from: `drawGraph` reads nothing else. */
export type DrawInput = {
  /** The canvas's context; its transform is set to `dpr` each frame. */
  ctx: CanvasRenderingContext2D;
  /** Canvas size in CSS pixels. */
  width: number;
  /** Canvas height in CSS pixels. */
  height: number;
  /** Device pixels per CSS pixel. */
  dpr: number;
  /** The scroller's position: which rows are in view. */
  scrollTop: number;
  /** Rows that exist. */
  rowCount: number;
  /** The row at an index, from one generation only; undefined when its page has not arrived (drawn blank). */
  row: (index: number) => GraphRow | undefined;
  /** The selected commit, filled and barred when in view; null when none. */
  selectedOid: string | null;
  /** The commits of the selected run, filled as the selected row is; built when the run changes, never per frame. Null when none. */
  run: ReadonlySet<string> | null;
  /** The colours and font to draw with. */
  theme: Theme;
  /** Lanes the graph column makes room for. */
  lanes: number;
  /** Seconds since the epoch, for relative dates. */
  now: number;
  /** The measuring cache, kept across frames by the caller. */
  text: TextFitter;
  /** What a ghost marks; null when there is none. */
  ghost: GhostMarks | null;
  /** The branch column's width. */
  refsWidth: number;
  /** The current local branch; null when HEAD is detached or unborn. */
  current: CurrentBranch | null;
  /** The branch a drag is over (local unless `kind` says), ringed on its commit's row; null when there is none. */
  target: { oid: string; name: string; kind?: "Local" | "Remote" } | null;
  /** The icons pills carry and which remote labels fold (`pillMarks`); none when absent or null. */
  marks?: PillMarks | null;
};

/** The current local branch and the text of its pill, `✓ name`: built when the branch changes, never per frame. */
export type CurrentBranch = { name: string; text: string };

/**
 * The current branch `name` (as listed) and its ticked pill's text (the name through
 * `oneLine`); called when the branch changes, never per frame.
 */
export function currentBranch(name: string): CurrentBranch {
  return { name, text: `✓ ${oneLine(name)}` };
}

/** What a frame tells its caller, which hands on only what changed. */
export type DrawResult = {
  /** Visible rows drawn with their data. */
  drawn: number;
  /** Visible rows that exist but whose data has not arrived. */
  blank: number;
  /** The highest lane any drawn row uses, plus one. */
  lanesUsed: number;
  /** The graph column's width in this frame. */
  graphWidth: number;
  /** Whether author and date were drawn: only while the subject keeps `SUBJECT_MIN` px. */
  meta: boolean;
};

/** The visible rows `[first, last)` at this scroll position. */
export function visibleRange(scrollTop: number, height: number, rowCount: number): [number, number] {
  const first = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT));
  const last = Math.min(rowCount, Math.ceil((scrollTop + height) / ROW_HEIGHT));
  return [first, Math.max(first, last)];
}

/**
 * The width of the graph column for `lanes` lanes in a canvas `width` wide whose branch
 * column is `refsWidth` wide: room for the lanes, at least `GRAPH_MIN`, at most
 * `MAX_GRAPH_SHARE` of what the branch column leaves; never below 0 (a window narrower
 * than the branch column).
 */
export function graphColumnWidth(lanes: number, width: number, refsWidth: number): number {
  return Math.min(Math.max(GRAPH_MIN, PAD + lanes * LANE_WIDTH), Math.max(0, Math.floor((width - refsWidth) * MAX_GRAPH_SHARE)));
}

/** Where the author's column starts in a canvas `width` wide. */
function authorColumn(width: number): number {
  return width - PAD - DATE_WIDTH - PAD - AUTHOR_WIDTH;
}

/**
 * Called for each thing placed: `index` is its index in the row's labels, -1 for a
 * ghost's pill, or -2 for the count of labels left out; `shown` is its text cut to fit;
 * it is drawn at `x`, `w` wide; `ticked` marks the current branch's pill; `marksShown` is
 * how many of its servers' marks it shows (the rest are counted in it); `localMark` says
 * whether the row's local pills start with the local mark (all of them or none).
 */
type Place = (index: number, shown: string, x: number, w: number, ticked: boolean, marksShown: number, localMark: boolean) => void;
/** The `index` a `Place` callback gets for a ghost's pill. */
const GHOST = -1;
/** The `index` a `Place` callback gets for the count of labels left out. */
const COUNT = -2;

/** Room a worktree's pill keeps before its text for its mark: the mark's 8 px and a 3 px gap. */
const MARK_ROOM = 11;
/** A branch's name cut to fit is readable when it shows at least this many characters (or all of a shorter name). */
const MIN_NAME = 3;

/**
 * One layout of a row's labels, as `placeLabels` writes it: each thing placed, in order, as
 * the `Place` callback gets it; how many labels it leaves out (`left`); whether its first pill
 * is a branch's whose name is cut (`cut`), whether that cut name is readable (`readable`: at
 * least `MIN_NAME` characters, or all of a shorter name) and how many of its characters it
 * shows up to `MIN_NAME` (`seen3`; `MIN_NAME` when not cut); whether any local pill was laid
 * out with the local mark (`usedLocal`); the x after the last thing placed (`last`). Two are
 * kept for the module's life and written over by every row, so laying a row out allocates
 * nothing once their lists have grown.
 */
type Layout = {
  n: number;
  k: number[];
  shown: string[];
  x: number[];
  w: number[];
  ticked: boolean[];
  marksShown: number[];
  left: number;
  cut: boolean;
  readable: boolean;
  seen3: number;
  usedLocal: boolean;
  withLocal: boolean;
  last: number;
};
/** An empty layout, made twice, at load. */
const emptyLayout = (): Layout => ({ n: 0, k: [], shown: [], x: [], w: [], ticked: [], marksShown: [], left: 0, cut: false, readable: true, seen3: MIN_NAME, usedLocal: false, withLocal: true, last: PAD });
/** Candidate A: the row laid out with the local marks. */
const withLocalMarks = emptyLayout();
/** Candidate B: the same row laid out without them, only when A is not perfect. */
const withoutLocalMarks = emptyLayout();

/** How many code points `s` has (a surrogate pair is one). Allocates nothing. */
function codePoints(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c < 0xdc00 || c > 0xdfff) n++;
  }
  return n;
}

/**
 * How many characters (code points) of the name `shown` shows: `name` cut to fit, with its `…`;
 * a ticked pill's `✓ ` is not counted. Infinite when shown whole.
 */
function seenOf(name: string, shown: string, ticked: boolean): number {
  if (shown === name) return Infinity;
  return Math.max(0, codePoints(shown) - (shown === "" ? 0 : 1) - (ticked ? 2 : 0));
}

/**
 * Whether layout `b` is better than `a`, in this order: (a) readable (its first pill, when a
 * branch's cut name, shows at least `MIN_NAME` characters or all of a shorter name) beats not;
 * (b) fewer labels hidden; (c) more of a cut name's first `MIN_NAME` characters shown. Equal is
 * not better: the layout with the marks wins a tie. Only the first pill is ever cut, and with as
 * many labels hidden the same labels are placed, so (c) compares the first pill alone.
 */
function better(b: Layout, a: Layout): boolean {
  if (b.readable !== a.readable) return b.readable;
  if (b.left !== a.left) return b.left < a.left;
  return b.seen3 > a.seen3;
}

/** The folder names of worktree labels (whose names are paths), made once per path, not per frame. */
const folderNames = new Map<string, string>();
/** Other labels' names through `oneLine`, made once per name, not per frame. */
const shownNames = new Map<string, string>();

/**
 * The text a label's pill shows, through `oneLine`: a worktree's folder name (its label's name
 * is its path), else the name. Remembered per name: a frame only looks it up.
 */
export function labelText(label: RefLabel): string {
  if (label.kind !== "Worktree") {
    let shown = shownNames.get(label.name);
    if (shown === undefined) {
      if (shownNames.size > 1000) shownNames.clear();
      shown = oneLine(label.name);
      shownNames.set(label.name, shown);
    }
    return shown;
  }
  let name = folderNames.get(label.name);
  if (name === undefined) {
    if (folderNames.size > 1000) folderNames.clear();
    // Shown as text with its invisible and direction characters as code points.
    name = oneLine(label.name.slice(label.name.lastIndexOf("/") + 1) || label.name);
    folderNames.set(label.name, name);
  }
  return name;
}


/**
 * The index of the current branch's local label in `refs` when HEAD's label is there too
 * (then its pill is ticked and HEAD's is left out); -1 otherwise. Allocates nothing.
 */
function tickIndex(refs: RefLabel[], current: CurrentBranch | null): number {
  if (current === null) return -1;
  let tick = -1;
  let head = false;
  for (let k = 0; k < refs.length; k++) {
    const kind = refs[k].kind;
    if (kind === "Head") head = true;
    else if (kind === "Local" && refs[k].name === current.name) tick = k;
  }
  return head ? tick : -1;
}

/**
 * The layout of a row's labels in the branch column, shared by the draw loop, the hit test
 * (`pillAt`, `labelAt`), the hidden count and the card's spans: the one place a pill's width
 * is worked out (`layoutRow` chooses between two of its layouts). From `PAD` up to `end`, 4 px
 * apart, each its text's width plus 8, plus the room for its marks (a worktree's; a local
 * branch's local mark before its name, `LOCAL_ROOM`, when `withLocal`, and its servers' after
 * it, from `marks`; a remote branch's server's icon before its name, `REMOTE_ROOM`), which a
 * pill cut to fit keeps whole:
 * 1. a ghost's pill (when `ghost` is not null);
 * 2. the row's labels in the core's order, except that when HEAD is on the row with the
 *    current branch's local label, HEAD's is left out and the current branch's comes first,
 *    with the ticked text; and a remote label that folds into a local label on the row
 *    (`foldedOnRow`) is left out, neither placed nor counted;
 * 3. the first pill is always placed, cut to the room (less the count's, when labels
 *    remain after it); each later one only if it fits whole, with the count after it when
 *    labels remain;
 * 4. when labels remain, the count `+N`.
 * The first pill shows the number of its servers' marks (from all down to none) that shows the
 * most characters of its name, the most marks among equals: a mark given up adds the pill's
 * `+k`, so fewer marks do not always leave more room. A first pill that is a local or a remote
 * branch's and has no room for even the icon it starts with is not placed: it is counted (no
 * column the app draws is that narrow; the function takes any width). Writes the layout into
 * `out` and returns it. Allocates nothing once `out`'s lists have grown.
 */
function placeLabels(
  refs: RefLabel[],
  ghost: string | null,
  current: CurrentBranch | null,
  end: number,
  text: TextFitter,
  marks: PillMarks | null,
  withLocal: boolean,
  out: Layout,
): Layout {
  out.n = 0;
  out.cut = false;
  out.readable = true;
  out.seen3 = MIN_NAME;
  out.usedLocal = false;
  out.withLocal = withLocal;
  const tick = tickIndex(refs, current);
  // Labels not placed yet; HEAD's is not shown when the current branch's pill is, nor a
  // remote label folded into a local pill on the row.
  let left = tick < 0 ? refs.length : refs.length - 1;
  for (let k = 0; k < refs.length; k++) if (foldedOnRow(refs[k], refs, marks)) left--;
  let x = PAD;
  let last = PAD;
  let first = true;
  // j = -2: the ghost's pill; j = -1: the current branch's; then the labels in order.
  for (let j = -2; j < refs.length; j++) {
    let k = j;
    let name: string;
    let extra = 0;
    // The room before the name for the icon the pill starts with; a branch's pill keeps it.
    let lead = 0;
    let branch = false;
    // A local branch's servers' marks, and how many of them the pill shows.
    let m: BranchMarks | undefined;
    let n = 0;
    if (j === -2) {
      if (ghost === null) continue;
      k = GHOST;
      name = ghost;
    } else {
      if (j === -1) {
        if (tick < 0) continue;
        k = tick;
        name = current!.text;
      } else {
        if (tick >= 0 && (j === tick || refs[j].kind === "Head")) continue;
        if (foldedOnRow(refs[j], refs, marks)) continue;
        name = labelText(refs[j]);
      }
      const kind = refs[k].kind;
      branch = kind === "Local" || kind === "Remote";
      if (kind === "Local" && withLocal) out.usedLocal = true;
      lead = kind === "Local" ? (withLocal ? LOCAL_ROOM : 0) : kind === "Remote" ? REMOTE_ROOM : kind === "Worktree" ? MARK_ROOM : 0;
      extra = lead;
      m = marksOf(refs[k], marks);
      if (m !== undefined) {
        n = m.kinds.length;
        extra = lead + marksRoom(m, text);
      }
    }
    const rest = k >= 0 ? left - 1 : left;
    const ticked = j === -1;
    let shown = name;
    let w: number;
    if (first) {
      const counted = rest > 0 ? 4 + text.width(countText(rest)) : 0;
      if (m !== undefined) {
        // The count of servers' marks that shows the most of the name; ties to more marks.
        let best = -1;
        let pick = 0;
        for (let t = m.kinds.length; t >= 0; t--) {
          const r = end - x - 8 - lead - marksRoom(m, text, t) - counted;
          if (r < 0) continue;
          const seen = seenOf(name, text.fit(name, r), ticked);
          if (seen > best) {
            best = seen;
            pick = t;
          }
          if (seen === Infinity) break;
        }
        n = pick;
        extra = lead + marksRoom(m, text, n);
      }
      const room = end - x - 8 - extra - counted;
      // A branch's pill keeps the icon it starts with: with no room for it, the pill is among the hidden.
      if (room < 0 && (branch && lead > 0)) break;
      shown = text.fit(name, room);
      w = text.width(shown) + 8 + extra;
      if (branch && shown !== name) {
        const seen = seenOf(name, shown, ticked);
        out.cut = true;
        out.readable = seen >= Math.min(MIN_NAME, codePoints(name) - (ticked ? 2 : 0));
        out.seen3 = Math.min(seen, MIN_NAME);
      }
    } else {
      w = text.width(name) + 8 + extra;
      if (x + w > end || (rest > 0 && x + w + 4 + text.width(countText(rest)) > end)) break;
    }
    first = false;
    left = rest;
    record(out, k, shown, x, w, ticked, n);
    last = x + w;
    x = last + 4;
  }
  out.left = left;
  if (left > 0) {
    const shown = countText(left);
    const w = text.width(shown);
    record(out, COUNT, shown, x, w, false, 0);
    last = x + w;
  }
  out.last = last;
  return out;
}

/** Appends one thing placed to `out`, writing over what an earlier row left there. */
function record(out: Layout, k: number, shown: string, x: number, w: number, ticked: boolean, marksShown: number) {
  const i = out.n++;
  out.k[i] = k;
  out.shown[i] = shown;
  out.x[i] = x;
  out.w[i] = w;
  out.ticked[i] = ticked;
  out.marksShown[i] = marksShown;
}

/**
 * Lays a row out and hands each thing placed to `place`, in order; returns the x after the last
 * thing placed, or `PAD` when nothing was. Two candidates: A, with the local marks, and B,
 * without them (all local pills of the row together). B is laid out only when A is not perfect
 * (it hides a label, or its first pill is a branch's cut name), and is used when it is `better`;
 * otherwise A stands. Allocates nothing once the two layouts' lists have grown.
 */
function layoutRow(
  refs: RefLabel[],
  ghost: string | null,
  current: CurrentBranch | null,
  end: number,
  text: TextFitter,
  marks: PillMarks | null,
  place: Place,
): number {
  // Most rows have no labels: nothing to lay out.
  if (refs.length === 0 && ghost === null) return PAD;
  const l = chooseLayout(refs, ghost, current, end, text, marks);
  for (let i = 0; i < l.n; i++) place(l.k[i], l.shown[i], l.x[i], l.w[i], l.ticked[i], l.marksShown[i], l.withLocal);
  return l.n === 0 ? PAD : l.last;
}

/** The layout `layoutRow` uses: candidate A, or B when A is not perfect and B is `better`. */
function chooseLayout(refs: RefLabel[], ghost: string | null, current: CurrentBranch | null, end: number, text: TextFitter, marks: PillMarks | null): Layout {
  const a = placeLabels(refs, ghost, current, end, text, marks, true, withLocalMarks);
  if (!a.usedLocal || (a.left === 0 && !a.cut)) return a;
  const b = placeLabels(refs, ghost, current, end, text, marks, false, withoutLocalMarks);
  return better(b, a) ? b : a;
}

/** One candidate layout, copied out for a test: what it places and how it scores. */
export type CandidateLayout = {
  /** Each thing placed, in order: its label's index (`-2` the count), text, x, width and servers' marks shown. */
  pills: { k: number; shown: string; x: number; w: number; marksShown: number }[];
  /** How many labels it leaves out. */
  left: number;
  /** Whether its first pill's cut branch name (when there is one) is readable. */
  readable: boolean;
  /** How many of that cut name's characters it shows, up to `MIN_NAME`. */
  seen3: number;
  /** Whether its local pills start with the local mark. */
  withLocal: boolean;
};

/**
 * Both candidate layouts of a row and the one `layoutRow` uses, copied out: for the tests that
 * compare them, never for drawing (it allocates). B is laid out here even when A is perfect.
 */
export function rowCandidates(
  row: GraphRow,
  refsWidth: number,
  current: CurrentBranch | null,
  text: TextFitter,
  marks: PillMarks | null,
): { a: CandidateLayout; b: CandidateLayout; chosen: CandidateLayout } {
  const copy = (l: Layout): CandidateLayout => ({
    pills: Array.from({ length: l.n }, (_, i) => ({ k: l.k[i], shown: l.shown[i], x: l.x[i], w: l.w[i], marksShown: l.marksShown[i] })),
    left: l.left,
    readable: l.readable,
    seen3: l.seen3,
    withLocal: l.withLocal,
  });
  const chosen = copy(chooseLayout(row.refs, null, current, refsWidth - PAD, text, marks));
  const a = copy(placeLabels(row.refs, null, current, refsWidth - PAD, text, marks, true, withLocalMarks));
  const b = copy(placeLabels(row.refs, null, current, refsWidth - PAD, text, marks, false, withoutLocalMarks));
  return { a, b, chosen };
}

/**
 * The label of `row` drawn under canvas x, or null: null on the count, on a ghost's pill,
 * between pills and anywhere outside the branch column. Lays the row out exactly as the
 * draw loop does, with the same current branch (`current`) and the ghost's pill text when
 * this row carries it (`ghost`, null on every other row).
 */
export function labelAt(
  row: GraphRow,
  x: number,
  refsWidth: number,
  current: CurrentBranch | null,
  ghost: string | null,
  text: TextFitter,
  marks: PillMarks | null = null,
): RefLabel | null {
  const hit = pillAt(row, x, refsWidth, current, ghost, text, marks);
  return typeof hit === "string" ? null : hit;
}

/**
 * What is drawn under canvas x in `row`'s branch column: a label, the count (`"count"`),
 * the ghost's pill (`"ghost"`), or null between pills and outside the column. Laid out as
 * `labelAt` lays it out.
 */
export function pillAt(
  row: GraphRow,
  x: number,
  refsWidth: number,
  current: CurrentBranch | null,
  ghost: string | null,
  text: TextFitter,
  marks: PillMarks | null = null,
): RefLabel | "count" | "ghost" | null {
  if (x >= refsWidth) return null;
  let hit: RefLabel | "count" | "ghost" | null = null;
  layoutRow(row.refs, ghost, current, refsWidth - PAD, text, marks, (k, _shown, left, w) => {
    if (x >= left && x < left + w) hit = k >= 0 ? row.refs[k] : k === COUNT ? "count" : "ghost";
  });
  return hit;
}

/**
 * Whether the branch column hides something of `row`: a name cut to fit, or a count of
 * labels left out (a folded remote label is not left out: its local pill tells it). Lays
 * the row out as the draw loop does, without a ghost's pill.
 */
export function hiddenLabels(row: GraphRow, refsWidth: number, current: CurrentBranch | null, text: TextFitter, marks: PillMarks | null = null): boolean {
  let hidden = false;
  layoutRow(row.refs, null, current, refsWidth - PAD, text, marks, (k, shown, _x, _w, ticked, marksShown) => {
    if (k === COUNT || (k >= 0 && shown !== (ticked ? current!.text : labelText(row.refs[k])))) hidden = true;
    // A pill showing fewer marks than it carries.
    else if (k >= 0 && marksShown < (marksOf(row.refs[k], marks)?.kinds.length ?? 0)) hidden = true;
  });
  return hidden;
}

/**
 * Writes into `out` (emptied first) the left and right x of each pill of `row` that carries
 * servers' marks, laid out as the draw loop lays it out without a ghost's pill. Called when
 * the pointer reaches a row, never per move; the move then compares x with these numbers.
 */
export function markedSpans(row: GraphRow, refsWidth: number, current: CurrentBranch | null, text: TextFitter, marks: PillMarks | null, out: number[]): void {
  out.length = 0;
  if (marks === null) return;
  layoutRow(row.refs, null, current, refsWidth - PAD, text, marks, (k, _shown, x, w) => {
    if (k >= 0 && marksOf(row.refs[k], marks) !== undefined) out.push(x, x + w);
  });
}

/**
 * Every label of `row` in the order the branch column places them: the current branch's
 * ticked label first when the row has it with HEAD's (and then no HEAD), then the others,
 * without a remote label folded into a local pill on the row (`marks`).
 */
export function fullLabels(row: GraphRow, current: CurrentBranch | null, marks: PillMarks | null = null): { label: RefLabel; ticked: boolean }[] {
  const tick = tickIndex(row.refs, current);
  const out: { label: RefLabel; ticked: boolean }[] = [];
  if (tick >= 0) out.push({ label: row.refs[tick], ticked: true });
  for (let k = 0; k < row.refs.length; k++) {
    if (tick >= 0 && (k === tick || row.refs[k].kind === "Head")) continue;
    if (foldedOnRow(row.refs[k], row.refs, marks)) continue;
    out.push({ label: row.refs[k], ticked: false });
  }
  return out;
}

/**
 * Reused by every frame, so a frame allocates no array per row and no object for the ring:
 * the rows the graph column draws lines for (index and row, the one above the view
 * included), and where the drag target's pill is on the row in hand.
 */
const linedAt: number[] = [];
/** The rows of `linedAt`, in the same order; emptied before the frame ends, so no row is held past it. */
const linedRows: GraphRow[] = [];
/** Where the drag target's pill is on the row in hand, and its kind; `set` while it is known. */
const ring: { set: boolean; kind: RefKind; x: number; w: number } = { set: false, kind: "Local", x: 0, w: 0 };

/**
 * Draws one frame of the rows in view: selection, then the graph column (bands, lines batched
 * by colour, dots, the ghost's parents) clipped to it, the bars, then each row's labels, its
 * line to the dot, summary, author and date. Allocates no array per row and no object for the
 * ring (the module's `linedAt`, `linedRows` and `ring` are reused), measures through `text`'s
 * caches, and reads nothing but `input`. A row in view whose data has not arrived is counted
 * as blank and left empty.
 */
export function drawGraph(input: DrawInput): DrawResult {
  const { ctx, width, height, dpr, scrollTop, rowCount, row, selectedOid, run, theme, now, text, ghost, refsWidth, current, target } = input;
  const marks = input.marks ?? null;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);
  ctx.font = theme.font;
  ctx.textBaseline = "middle";
  text.setFont(ctx, theme.font);

  const [first, last] = visibleRange(scrollTop, height, rowCount);
  const y = (index: number) => index * ROW_HEIGHT - scrollTop;
  const graphWidth = graphColumnWidth(input.lanes, width, refsWidth);
  // The graph column's right edge, where the message column's bar stands.
  const edge = refsWidth + graphWidth;
  const laneX = (lane: number) => refsWidth + LANE_0_X + lane * LANE_WIDTH;
  const colour = (n: number) => theme.lanes[n % theme.lanes.length];

  let drawn = 0;
  let blank = 0;
  let lanesUsed = 0;

  // Selection behind everything, with an accent bar at the row's left edge: the fill alone
  // is faint (1.16:1 in light). Only for the selected rows in view.
  for (let i = first; i < last; i++) {
    const r = row(i);
    if (r && (r.oid === selectedOid || run?.has(r.oid))) {
      ctx.fillStyle = theme.selection;
      ctx.fillRect(0, y(i), width, ROW_HEIGHT);
      ctx.fillStyle = theme.accent;
      ctx.fillRect(0, y(i), SELECTED_BAR, ROW_HEIGHT);
    }
  }

  // The graph column: bands, lines, dots, clipped to it.
  ctx.save();
  ctx.beginPath();
  ctx.rect(refsWidth, 0, graphWidth, height);
  ctx.clip();
  linedAt.length = 0;
  linedRows.length = 0;
  for (let i = Math.max(0, first - 1); i < last; i++) {
    const r = row(i);
    if (r) {
      linedAt.push(i);
      linedRows.push(r);
    }
  }
  // Bands, batched by colour like the lines: from each row's dot to the column's edge.
  ctx.globalAlpha = BAND_ALPHA;
  for (let p = 0; p < theme.lanes.length; p++) {
    let any = false;
    ctx.beginPath();
    for (let n = 0; n < linedAt.length; n++) {
      const i = linedAt[n];
      const r = linedRows[n];
      if (i < first || r.color % theme.lanes.length !== p) continue;
      const cx = laneX(r.lane);
      ctx.rect(cx, y(i) + 1, edge - cx, ROW_HEIGHT - 2);
      any = true;
    }
    if (!any) continue;
    ctx.fillStyle = theme.lanes[p];
    ctx.fill();
  }
  ctx.globalAlpha = 1;
  // Lines, batched by colour. The row above the first visible one reaches into it.
  ctx.lineWidth = 1.5;
  // One path per palette colour: a handful of strokes per frame, whatever the row count.
  for (let p = 0; p < theme.lanes.length; p++) {
    ctx.strokeStyle = theme.lanes[p];
    ctx.beginPath();
    for (let n = 0; n < linedAt.length; n++) {
      const i = linedAt[n];
      const r = linedRows[n];
      const y1 = y(i) + ROW_HEIGHT / 2;
      const y2 = y1 + ROW_HEIGHT;
      for (const e of r.edges) {
        if (e.color % theme.lanes.length !== p) continue;
        const x1 = laneX(e.from);
        const x2 = laneX(e.to);
        ctx.moveTo(x1, y1);
        if (x1 === x2) ctx.lineTo(x2, y2);
        else ctx.bezierCurveTo(x1, y1 + ROW_HEIGHT / 2, x2, y2 - ROW_HEIGHT / 2, x2, y2);
      }
    }
    ctx.stroke();
  }
  // Dots.
  for (let i = first; i < last; i++) {
    const r = row(i);
    if (!r) continue;
    const cx = laneX(r.lane);
    const cy = y(i) + ROW_HEIGHT / 2;
    ctx.beginPath();
    ctx.arc(cx, cy, r.is_merge ? DOT_RADIUS + 0.5 : DOT_RADIUS, 0, Math.PI * 2);
    if (r.is_merge) {
      ctx.fillStyle = theme.bg;
      ctx.fill();
      ctx.strokeStyle = colour(r.color);
      ctx.lineWidth = 2;
      ctx.stroke();
      ctx.lineWidth = 1.5;
    } else {
      ctx.fillStyle = colour(r.color);
      ctx.fill();
    }
  }
  // The ghost's rows: its pill's row, and its parents' rings and lines inside the clip.
  let ghostRow = -1;
  if (ghost !== null) ghostRow = drawGhostParents(ctx, ghost, theme, row, first, last, y, laneX(0), laneX);
  ctx.restore();

  // Bars where the message column starts, batched by colour.
  for (let p = 0; p < theme.lanes.length; p++) {
    let any = false;
    ctx.beginPath();
    for (let n = 0; n < linedAt.length; n++) {
      const i = linedAt[n];
      const r = linedRows[n];
      if (i < first || r.color % theme.lanes.length !== p) continue;
      ctx.rect(edge, y(i) + 1, BAR_WIDTH, ROW_HEIGHT - 2);
      any = true;
    }
    if (!any) continue;
    ctx.fillStyle = theme.lanes[p];
    ctx.fill();
  }

  // The rows are not held past the frame.
  linedRows.length = 0;

  // Text, and each labelled row's line from its labels to its dot.
  const dateX = width - PAD - DATE_WIDTH;
  const authorX = authorColumn(width);
  const summaryX = edge + BAR_WIDTH + PAD;
  // One decision per frame: author and date only while the subject keeps its room;
  // otherwise the subject runs to the right edge.
  const meta = authorX >= summaryX + SUBJECT_MIN;
  const summaryRoom = (meta ? authorX : width) - PAD - summaryX;
  const labelEnd = refsWidth - PAD;
  // What the label callback draws for the row in hand.
  let cy = 0;
  let labels: RefLabel[] = [];
  let laneColour = "";
  // The row in hand holds the drag's target: its pill gets the ring, stroked after the
  // row's connector line so the line does not cross it (where it is kept until then).
  let ringed = false;
  ring.set = false;
  const place: Place = (k, shown, x, w, ticked, marksShown, localMark) => {
    if (k === GHOST) drawGhostLabel(ctx, theme, shown, x, w, cy);
    else if (k === COUNT) {
      ctx.fillStyle = theme.muted;
      ctx.fillText(shown, x, cy);
    } else {
      const kind = ticked ? "Head" : labels[k].kind;
      drawLabel(ctx, theme, shown, kind, localMark && labels[k].kind === "Local", laneColour, x, w, cy, marksOf(labels[k], marks), marksShown, text, remoteKind(labels[k], marks));
      if (ringed && labels[k].kind === (target!.kind ?? "Local") && labels[k].name === target!.name) {
        ring.set = true;
        ring.kind = kind;
        ring.x = x;
        ring.w = w;
      }
    }
  };
  for (let i = first; i < last; i++) {
    const r = row(i);
    if (!r) {
      blank++;
      continue;
    }
    drawn++;
    for (const e of r.edges) lanesUsed = Math.max(lanesUsed, e.from + 1, e.to + 1);
    lanesUsed = Math.max(lanesUsed, r.lane + 1);
    cy = y(i) + ROW_HEIGHT / 2;
    labels = r.refs;
    laneColour = colour(r.color);
    // One comparison, on a labelled row, and only during a drag over a branch.
    ringed = target !== null && labels.length > 0 && r.oid === target.oid;
    const x = layoutRow(r.refs, i === ghostRow ? ghost!.label!.text : null, current, labelEnd, text, marks, place);
    if (x > PAD) {
      // To the dot's left edge (a merge's ring is wider), never into the message column.
      const to = Math.min(laneX(r.lane) - (r.is_merge ? DOT_RADIUS + 1.5 : DOT_RADIUS), edge);
      ctx.strokeStyle = laneColour;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(x, cy);
      ctx.lineTo(to, cy);
      ctx.stroke();
      // Only the ringed row has one: a ringed row has labels, so it comes here.
      if (ringed && ring.set) {
        drawRing(ctx, theme, ring.kind, ring.x, ring.w, cy);
        ring.set = false;
      }
    }
    if (summaryRoom > 0) {
      ctx.fillStyle = theme.fg;
      ctx.fillText(text.fit(r.summary, summaryRoom), summaryX, cy);
    }
    if (!meta) continue;
    ctx.fillStyle = theme.muted;
    ctx.fillText(text.fit(r.author, AUTHOR_WIDTH), authorX, cy);
    ctx.fillText(relativeTime(r.time, now), dateX, cy);
  }
  return { drawn, blank, lanesUsed, graphWidth, meta };
}

/**
 * Draws the rings and lines of `ghost`'s parents that are in view (the graph column's
 * clip is in force), each line from lane 0's top at `x0`, and returns the row of its pill in view, or -1.
 */
function drawGhostParents(
  ctx: CanvasRenderingContext2D,
  ghost: GhostMarks,
  theme: Theme,
  row: (index: number) => GraphRow | undefined,
  first: number,
  last: number,
  y: (index: number) => number,
  x0: number,
  laneX: (lane: number) => number,
): number {
  let labelRow = -1;
  let marked = false;
  for (let i = first; i < last; i++) {
    const r = row(i);
    if (!r) continue;
    if (ghost.label !== null && r.oid === ghost.label.oid) labelRow = i;
    if (!ghost.parents.includes(r.oid)) continue;
    if (!marked) {
      marked = true;
      ctx.setLineDash(GHOST_DASH);
      ctx.strokeStyle = theme.accent;
      ctx.lineWidth = 1.5;
    }
    const cx = laneX(r.lane);
    const cy = y(i) + ROW_HEIGHT / 2;
    const ring = DOT_RADIUS + 3;
    // From the top of lane 0 (`x0`), under the working row's ring, leaving and arriving upright.
    const end = cy - ring;
    ctx.beginPath();
    ctx.moveTo(x0, 0);
    ctx.bezierCurveTo(x0, end / 2, cx, end / 2, cx, end);
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(cx, cy, ring, 0, Math.PI * 2);
    ctx.stroke();
  }
  if (marked) ctx.setLineDash(NO_DASH);
  return labelRow;
}

/** A ghost's pill: dashed, stroked only, its text in the accent colour. */
function drawGhostLabel(ctx: CanvasRenderingContext2D, theme: Theme, shown: string, x: number, w: number, cy: number) {
  ctx.beginPath();
  ctx.roundRect(x, cy - PILL_HEIGHT / 2, w, PILL_HEIGHT, PILL_HEIGHT / 2);
  ctx.setLineDash(GHOST_DASH);
  ctx.strokeStyle = theme.accent;
  ctx.lineWidth = 1.5;
  ctx.stroke();
  ctx.setLineDash(NO_DASH);
  ctx.fillStyle = theme.accent;
  ctx.fillText(shown, x + 4, cy);
}

/** The drag's target: an accent ring 1.5 px wide, 2 px outside the pill, its corners' radius 2 more. */
function drawRing(ctx: CanvasRenderingContext2D, theme: Theme, kind: RefKind, x: number, w: number, cy: number) {
  ctx.strokeStyle = theme.accent;
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.roundRect(x - 2, cy - PILL_HEIGHT / 2 - 2, w + 4, PILL_HEIGHT + 4, PILL_STYLES[kind].radius + 2);
  ctx.stroke();
}

/** A theme colour a pill is painted with, or `lane`: its row's lane colour. */
export type Paint = "bg" | "fg" | "muted" | "accent" | "lane";
/** How a pill of a kind is painted: filled or outlined (1 px), its text's colour, its corners' radius. */
export type PillStyle = { fill: Paint | null; stroke: Paint | null; text: Paint; radius: number };
/** The one table of pill looks, for the canvas and the hover card. The current branch's ticked pill is drawn as `Head`. */
export const PILL_STYLES: Record<RefKind, PillStyle> = {
  Head: { fill: "accent", stroke: null, text: "bg", radius: PILL_HEIGHT / 2 },
  Local: { fill: "lane", stroke: null, text: "bg", radius: PILL_HEIGHT / 2 },
  Remote: { fill: null, stroke: "lane", text: "muted", radius: PILL_HEIGHT / 2 },
  Tag: { fill: null, stroke: "fg", text: "fg", radius: 1 },
  Worktree: { fill: null, stroke: "muted", text: "fg", radius: 3 },
};

/** The colour `paint` stands for in `theme`, on a row whose lane colour is `laneColour`. */
export function paintColour(paint: Paint, theme: Theme, laneColour: string): string {
  return paint === "lane" ? laneColour : theme[paint];
}

/**
 * A reference label, `w` wide at `x`, drawn as `kind` (the current branch's as `Head`); a
 * local branch's (`local`, the current branch's too, unless its row is drawn without local
 * marks) starts with the local mark and, on the same commit as a counterpart, ends with the first `marksShown` of its servers' marks
 * (`marks`); a remote branch's starts with its server's icon (`server`).
 */
function drawLabel(
  ctx: CanvasRenderingContext2D,
  theme: Theme,
  shown: string,
  kind: RefKind,
  local: boolean,
  laneColour: string,
  x: number,
  w: number,
  cy: number,
  marks: BranchMarks | undefined,
  marksShown: number,
  text: TextFitter,
  server: HostKind,
) {
  const style = PILL_STYLES[kind];
  ctx.beginPath();
  ctx.roundRect(x, cy - PILL_HEIGHT / 2, w, PILL_HEIGHT, style.radius);
  if (style.fill !== null) {
    ctx.fillStyle = paintColour(style.fill, theme, laneColour);
    ctx.fill();
  }
  if (style.stroke !== null) {
    ctx.strokeStyle = paintColour(style.stroke, theme, laneColour);
    ctx.lineWidth = 1;
    ctx.stroke();
  }
  ctx.fillStyle = paintColour(style.text, theme, laneColour);
  if (kind === "Worktree") {
    drawWorktreeMark(ctx, paintColour(style.text, theme, laneColour), x + 4, cy);
    ctx.fillText(shown, x + 4 + MARK_ROOM, cy);
    return;
  }
  if (kind === "Remote") {
    drawHostMark(ctx, server, x + 4, cy, paintColour(style.text, theme, laneColour));
    ctx.fillText(shown, x + 4 + MARK_SIZE + MARK_GAP, cy);
    return;
  }
  if (local) {
    drawLocalMark(ctx, x + 4, cy, paintColour(style.text, theme, laneColour));
    ctx.fillText(shown, x + 4 + LOCAL_ROOM, cy);
  } else ctx.fillText(shown, x + 4, cy);
  // After the name, at the pill's right end less its padding.
  if (marks !== undefined) drawMarks(ctx, marks, marksShown, x + w - 4 - marksRoom(marks, text, marksShown), cy, paintColour(style.text, theme, laneColour));
}

/**
 * A worktree's mark, 8 px wide and centred on `cy`: a folder's outline, its tab on the
 * left, as the panel's worktree icon draws it.
 */
function drawWorktreeMark(ctx: CanvasRenderingContext2D, colour: string, x: number, cy: number) {
  ctx.beginPath();
  ctx.moveTo(x, cy - 3);
  ctx.lineTo(x + 3, cy - 3);
  ctx.lineTo(x + 4, cy - 2);
  ctx.lineTo(x + 8, cy - 2);
  ctx.lineTo(x + 8, cy + 3);
  ctx.lineTo(x, cy + 3);
  ctx.closePath();
  ctx.strokeStyle = colour;
  ctx.lineWidth = 1;
  ctx.stroke();
}

/** `0s`…`59s`, `0m`…`59m`, `0h`…`23h` and `0d`…`27d`, built once (as `COUNTS`), not per row per frame. */
const counted = (n: number, unit: string) => Array.from({ length: n }, (_, i) => `${i}${unit}`);
/** `0s`…`59s`. */
const SECONDS = counted(60, "s");
/** `0m`…`59m`. */
const MINUTES = counted(60, "m");
/** `0h`…`23h`. */
const HOURS = counted(24, "h");
/** `0d`…`27d`. */
const DAYS = counted(28, "d");
/** The dates of rows older than four weeks, made once per time, not per frame; cleared past 1,000 and with the fitter's caches. */
const dates = new Map<number, string>();

/** "45s", "12m", "3h", "6d"; older than four weeks, the date. */
export function relativeTime(time: number, now: number): string {
  const s = Math.max(0, now - time);
  if (s < 60) return SECONDS[Math.floor(s)];
  if (s < 3600) return MINUTES[Math.floor(s / 60)];
  if (s < 86_400) return HOURS[Math.floor(s / 3600)];
  if (s < 28 * 86_400) return DAYS[Math.floor(s / 86_400)];
  let date = dates.get(time);
  if (date === undefined) {
    if (dates.size > 1000) dates.clear();
    const d = new Date(time * 1000);
    date = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    dates.set(time, date);
  }
  return date;
}

/** One grapheme segmenter for every cut, made once; null where `Intl.Segmenter` is missing. */
const graphemes = typeof Intl !== "undefined" && "Segmenter" in Intl ? new Intl.Segmenter(undefined, { granularity: "grapheme" }) : null;

/**
 * The last place at or before UTF-16 unit `at` of `s` where a character (grapheme) ends:
 * never inside an emoji, a skin tone or a combining sequence. Two characters below U+0300
 * either side always part there, with no segmenting; else one segment is looked up.
 */
function graphemeCut(s: string, at: number): number {
  if (at <= 0 || at >= s.length) return at;
  if (s.charCodeAt(at - 1) < 0x300 && s.charCodeAt(at) < 0x300) return at;
  if (graphemes !== null) return graphemes.segment(s).containing(at)?.index ?? at;
  // No segmenter: at least never inside a surrogate pair.
  const low = s.charCodeAt(at);
  return low >= 0xdc00 && low <= 0xdfff ? at - 1 : at;
}

/**
 * Cuts text to a width by measuring, with an ellipsis, and remembers the results:
 * the same rows are drawn every frame while they stay on screen.
 */
export class TextFitter {
  /** The font the caches were measured in; a new one clears them. */
  private font = "";
  /** The context measured with; null before the first frame (then 7 px a character is assumed). */
  private ctx: CanvasRenderingContext2D | null = null;
  /** Measured widths by text; cleared past 4,000 entries. */
  private widths = new Map<string, number>();
  /** Fitted texts by whole width, then text: no key string is built per row per frame. */
  private fitted = new Map<number, Map<string, string>>();
  /** Entries across every width of `fitted`. */
  private fittedSize = 0;

  /** Each frame: the context to measure with, and its font; a new font clears every cache. */
  setFont(ctx: CanvasRenderingContext2D, font: string) {
    this.ctx = ctx;
    if (font !== this.font) this.clear();
    this.font = font;
  }

  /** Forgets every width, fitted text and remembered date: called on a theme change and a new font. */
  clear() {
    this.widths.clear();
    this.fitted.clear();
    this.fittedSize = 0;
    dates.clear();
  }

  /** `s`'s width in the current font, measured once and remembered. */
  width(s: string): number {
    let w = this.widths.get(s);
    if (w === undefined) {
      if (this.widths.size > 4000) this.widths.clear();
      w = this.ctx ? this.ctx.measureText(s).width : s.length * 7;
      this.widths.set(s, w);
    }
    return w;
  }

  /**
   * `s` through `oneLine`, cut with an ellipsis to fit `max` px (whole when it fits and is not
   * over `TEXT_CAP`; empty when not even one character with the ellipsis fits), by binary
   * search on measured widths, never inside a character. Remembered per whole width and text
   * (`given`, before cleaning), so the cleaning runs on a miss only; cleared past 4,000 entries.
   */
  fit(given: string, max: number): string {
    if (max <= 0) return "";
    const room = Math.floor(max);
    let byText = this.fitted.get(room);
    const hit = byText?.get(given);
    if (hit !== undefined) return hit;
    const s = oneLine(given);
    if (this.fittedSize > 4000) {
      this.fitted.clear();
      this.fittedSize = 0;
      byText = undefined;
    }
    const capped = s.length > TEXT_CAP ? s.slice(0, TEXT_CAP) : s;
    let out = capped;
    if (capped !== s || this.measure(capped) > max) {
      let lo = 0;
      let hi = capped.length;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        if (this.measure(capped.slice(0, mid) + "…") <= max) lo = mid;
        else hi = mid - 1;
      }
      // Back to where a character ends (the text cut at the cap may end inside one). On a cut,
      // which is remembered: never per frame.
      lo = graphemeCut(capped !== s ? s : capped, lo);
      out = lo === 0 ? "" : capped.slice(0, lo) + "…";
    }
    if (byText === undefined) {
      byText = new Map();
      this.fitted.set(room, byText);
    }
    byText.set(given, out);
    this.fittedSize++;
    return out;
  }

  /** Measures `s` without remembering it: the binary search's trial cuts. */
  private measure(s: string): number {
    return this.ctx ? this.ctx.measureText(s).width : s.length * 7;
  }
}

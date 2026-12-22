/**
 * Draws the visible rows of the commit graph on one canvas: lanes, commit dots,
 * reference labels, summary, author and date. Every colour comes from the theme's CSS
 * variables; every piece of repository text is drawn with `fillText` and cut to fit
 * by measuring, never by markup.
 *
 * A ghost (what an action about to be chosen would do) adds dashed marks in the accent
 * colour on rows in view: a pill before one row's own labels, and a ring around each
 * parent's dot with a line to it from the top of lane 0. With no ghost a frame does one
 * null check more than without the feature.
 */
import type { GraphRow, RefKind } from "../../ipc/bindings";
import type { GhostMarks } from "../ghost/ghostText";

/** Height of one row, in CSS pixels. */
export const ROW_HEIGHT = 24;
/** Horizontal distance between lanes. */
export const LANE_WIDTH = 10;
/** The graph column never takes more than this share of the canvas. */
const MAX_GRAPH_SHARE = 0.4;
const DOT_RADIUS = 3.5;
const AUTHOR_WIDTH = 140;
const DATE_WIDTH = 84;
const LABEL_MAX_WIDTH = 140;
const PAD = 8;
/** The x of lane 0's dots; the working row's ring stands there too. */
export const LANE_0_X = PAD + LANE_WIDTH / 2;
/** A ghost's marks: dashed, 4 on and 3 off. */
const GHOST_DASH = [4, 3];
const NO_DASH: number[] = [];
/** Text longer than this is cut before it is measured; nothing longer fits a row. */
const TEXT_CAP = 400;

export type Theme = {
  bg: string;
  fg: string;
  muted: string;
  accent: string;
  selection: string;
  lanes: string[];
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
    font: `12px ${fontFamily}`,
  };
}

export type DrawInput = {
  ctx: CanvasRenderingContext2D;
  /** Canvas size in CSS pixels. */
  width: number;
  height: number;
  dpr: number;
  scrollTop: number;
  /** Rows that exist. */
  rowCount: number;
  row: (index: number) => GraphRow | undefined;
  selectedOid: string | null;
  theme: Theme;
  /** Lanes the graph column makes room for. */
  lanes: number;
  /** Seconds since the epoch, for relative dates. */
  now: number;
  text: TextFitter;
  /** What a ghost marks; null when there is none. */
  ghost: GhostMarks | null;
};

export type DrawResult = {
  /** Visible rows drawn with their data. */
  drawn: number;
  /** Visible rows that exist but whose data has not arrived. */
  blank: number;
  /** The highest lane any drawn row uses, plus one. */
  lanesUsed: number;
};

/** The visible rows `[first, last)` at this scroll position. */
export function visibleRange(scrollTop: number, height: number, rowCount: number): [number, number] {
  const first = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT));
  const last = Math.min(rowCount, Math.ceil((scrollTop + height) / ROW_HEIGHT));
  return [first, Math.max(first, last)];
}

export function drawGraph(input: DrawInput): DrawResult {
  const { ctx, width, height, dpr, scrollTop, rowCount, row, selectedOid, theme, now, text, ghost } = input;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);
  ctx.font = theme.font;
  ctx.textBaseline = "middle";
  text.setFont(ctx, theme.font);

  const [first, last] = visibleRange(scrollTop, height, rowCount);
  const y = (index: number) => index * ROW_HEIGHT - scrollTop;
  const graphWidth = Math.min(PAD + input.lanes * LANE_WIDTH, Math.floor(width * MAX_GRAPH_SHARE));
  const laneX = (lane: number) => PAD + lane * LANE_WIDTH + LANE_WIDTH / 2;
  const colour = (n: number) => theme.lanes[n % theme.lanes.length];

  let drawn = 0;
  let blank = 0;
  let lanesUsed = 0;

  // Selection behind everything.
  for (let i = first; i < last; i++) {
    const r = row(i);
    if (r && r.oid === selectedOid) {
      ctx.fillStyle = theme.selection;
      ctx.fillRect(0, y(i), width, ROW_HEIGHT);
    }
  }

  // Lines, batched by colour. The row above the first visible one reaches into it.
  ctx.save();
  ctx.beginPath();
  ctx.rect(0, 0, graphWidth, height);
  ctx.clip();
  ctx.lineWidth = 1.5;
  const lined: [number, GraphRow][] = [];
  for (let i = Math.max(0, first - 1); i < last; i++) {
    const r = row(i);
    if (r) lined.push([i, r]);
  }
  // One path per palette colour: a handful of strokes per frame, whatever the row count.
  for (let p = 0; p < theme.lanes.length; p++) {
    ctx.strokeStyle = theme.lanes[p];
    ctx.beginPath();
    for (const [i, r] of lined) {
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
  if (ghost !== null) ghostRow = drawGhostParents(ctx, ghost, theme, row, first, last, y, laneX);
  ctx.restore();

  // Text.
  const dateX = width - PAD - DATE_WIDTH;
  const authorX = dateX - PAD - AUTHOR_WIDTH;
  for (let i = first; i < last; i++) {
    const r = row(i);
    if (!r) {
      blank++;
      continue;
    }
    drawn++;
    for (const e of r.edges) lanesUsed = Math.max(lanesUsed, e.from + 1, e.to + 1);
    lanesUsed = Math.max(lanesUsed, r.lane + 1);
    const cy = y(i) + ROW_HEIGHT / 2;
    let x = graphWidth + PAD;
    if (i === ghostRow) x = drawGhostLabel(ctx, text, theme, ghost!.label!.text, x, cy, authorX - 40 - x) + 4;
    for (const ref of r.refs) {
      if (x > authorX - 40) break;
      x = drawLabel(ctx, text, theme, ref.name, ref.kind, colour(r.color), x, cy, authorX - 40 - x) + 4;
    }
    ctx.fillStyle = theme.fg;
    ctx.fillText(text.fit(r.summary, authorX - PAD - x), x, cy);
    ctx.fillStyle = theme.muted;
    ctx.fillText(text.fit(r.author, AUTHOR_WIDTH), authorX, cy);
    ctx.fillText(relativeTime(r.time, now), dateX, cy);
  }
  return { drawn, blank, lanesUsed };
}

/**
 * Draws the rings and lines of `ghost`'s parents that are in view (the lane clip is in
 * force), and returns the row of its pill in view, or -1.
 */
function drawGhostParents(
  ctx: CanvasRenderingContext2D,
  ghost: GhostMarks,
  theme: Theme,
  row: (index: number) => GraphRow | undefined,
  first: number,
  last: number,
  y: (index: number) => number,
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
    // From the top of lane 0, under the working row's ring, leaving and arriving upright.
    const x0 = LANE_0_X;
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

/** A ghost's pill: dashed, stroked only, its text in the accent colour; returns the x just past it. */
function drawGhostLabel(ctx: CanvasRenderingContext2D, text: TextFitter, theme: Theme, name: string, x: number, cy: number, room: number): number {
  const shown = text.fit(name, Math.min(LABEL_MAX_WIDTH, room - 8));
  const w = text.width(shown) + 8;
  ctx.beginPath();
  ctx.roundRect(x, cy - 8, w, 16, 8);
  ctx.setLineDash(GHOST_DASH);
  ctx.strokeStyle = theme.accent;
  ctx.lineWidth = 1.5;
  ctx.stroke();
  ctx.setLineDash(NO_DASH);
  ctx.fillStyle = theme.accent;
  ctx.fillText(shown, x + 4, cy);
  return x + w;
}

/** A reference label; returns the x just past it. */
function drawLabel(
  ctx: CanvasRenderingContext2D,
  text: TextFitter,
  theme: Theme,
  name: string,
  kind: RefKind,
  laneColour: string,
  x: number,
  cy: number,
  room: number,
): number {
  const shown = text.fit(name, Math.min(LABEL_MAX_WIDTH, room - 8));
  const w = text.width(shown) + 8;
  const top = cy - 8;
  ctx.beginPath();
  ctx.roundRect(x, top, w, 16, kind === "Tag" ? 1 : 8);
  if (kind === "Head") {
    ctx.fillStyle = theme.accent;
    ctx.fill();
    ctx.fillStyle = theme.bg;
  } else if (kind === "Local") {
    ctx.fillStyle = laneColour;
    ctx.fill();
    ctx.fillStyle = theme.bg;
  } else {
    ctx.strokeStyle = kind === "Tag" ? theme.fg : laneColour;
    ctx.lineWidth = 1;
    ctx.stroke();
    ctx.fillStyle = kind === "Tag" ? theme.fg : theme.muted;
  }
  ctx.fillText(shown, x + 4, cy);
  return x + w;
}

/** "45s", "12m", "3h", "6d"; older than four weeks, the date. */
export function relativeTime(time: number, now: number): string {
  const s = Math.max(0, now - time);
  if (s < 60) return `${Math.floor(s)}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86_400) return `${Math.floor(s / 3600)}h`;
  if (s < 28 * 86_400) return `${Math.floor(s / 86_400)}d`;
  const d = new Date(time * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/**
 * Cuts text to a width by measuring, with an ellipsis, and remembers the results:
 * the same rows are drawn every frame while they stay on screen.
 */
export class TextFitter {
  private font = "";
  private ctx: CanvasRenderingContext2D | null = null;
  private widths = new Map<string, number>();
  private fitted = new Map<string, string>();

  setFont(ctx: CanvasRenderingContext2D, font: string) {
    this.ctx = ctx;
    if (font !== this.font) this.clear();
    this.font = font;
  }

  clear() {
    this.widths.clear();
    this.fitted.clear();
  }

  width(s: string): number {
    let w = this.widths.get(s);
    if (w === undefined) {
      if (this.widths.size > 4000) this.widths.clear();
      w = this.ctx ? this.ctx.measureText(s).width : s.length * 7;
      this.widths.set(s, w);
    }
    return w;
  }

  fit(s: string, max: number): string {
    if (max <= 0) return "";
    const key = `${Math.floor(max)}\u0000${s}`;
    const hit = this.fitted.get(key);
    if (hit !== undefined) return hit;
    if (this.fitted.size > 4000) this.fitted.clear();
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
      out = lo === 0 ? "" : capped.slice(0, lo) + "…";
    }
    this.fitted.set(key, out);
    return out;
  }

  private measure(s: string): number {
    return this.ctx ? this.ctx.measureText(s).width : s.length * 7;
  }
}

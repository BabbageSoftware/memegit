/**
 * The icons a local branch's pill carries in the graph when the branch is on a remote, and
 * what its hover card and its spoken description say about where: worked out once per
 * references read (`remoteMarks`), never while drawing. Each mark is prepared once as a
 * `Path2D`; a frame only looks a branch up and fills prepared paths.
 */
import type { GraphRow, RefLabel, Refs_Serialize } from "../../ipc/bindings";
import { HOST_MARKS, SERVER_GLYPH } from "../icons/hostPaths";
import { oneLine } from "../oplog/text";
import { branchRemotes, type RemotePlace } from "../refs/branchRemotes";
import type { HostKind } from "../remotes/host";

/** A mark's height and width in the pill, in CSS pixels. */
export const MARK_SIZE = 11;
/** Before each mark (and before the count), after the name. */
export const MARK_GAP = 3;
/** At most this many marks in a pill; then `+N`. */
const MOST = 3;
/** `+0`…`+4`, made once: the kinds of server a pill does not show (there are four kinds). */
const MORE = ["+0", "+1", "+2", "+3", "+4"];

/** What a local branch on a remote carries. */
export type BranchMarks = {
  /** One per kind of server, in the order of its remotes, at most three. */
  kinds: readonly HostKind[];
  /** `+N` for the kinds left out; null when none is. */
  more: string | null;
  /** How many kinds of server, shown or not. */
  total: number;
  /** The card's lines, one per remote in order: `On origin (github.com)`, or `On NAME`. */
  where: readonly string[];
  /** For a screen reader: `on origin`, `on origin and upstream`. */
  spoken: string;
};

/** Each local branch on a remote, by name, and what it carries. */
export type RemoteMarks = ReadonlyMap<string, BranchMarks>;

/** What every local branch of `refs` on a remote carries; empty with no references. */
export function remoteMarks(refs: Refs_Serialize | null): RemoteMarks {
  const out = new Map<string, BranchMarks>();
  for (const [name, places] of branchRemotes(refs)) out.set(name, marksFor(places));
  return out;
}

/** What a branch on `places` (in order, at least one) carries. */
export function marksFor(places: readonly RemotePlace[]): BranchMarks {
  const kinds: HostKind[] = [];
  for (const p of places) if (!kinds.includes(p.server.kind)) kinds.push(p.server.kind);
  return {
    kinds: kinds.slice(0, MOST),
    more: kinds.length > MOST ? MORE[kinds.length - MOST] : null,
    total: kinds.length,
    where: places.map(whereLine),
    spoken: spokenPlaces(places.map((p) => p.remote)),
  };
}

/** `On origin (github.com)`; `On NAME` when the address gives no host. */
export function whereLine(place: RemotePlace): string {
  const name = oneLine(place.remote);
  return place.server.host === null ? `On ${name}` : `On ${name} (${place.server.host})`;
}

/** `on origin`, `on origin and upstream`, `on origin, a and b`. */
export function spokenPlaces(remotes: readonly string[]): string {
  const names = remotes.map(oneLine);
  const last = names.pop()!;
  return names.length === 0 ? `on ${last}` : `on ${names.join(", ")} and ${last}`;
}

/** Whether a local branch of `row` carries marks. Allocates nothing. */
export function rowOnRemote(row: GraphRow, marks: RemoteMarks | null): boolean {
  if (marks === null || marks.size === 0) return false;
  for (const label of row.refs) if (label.kind === "Local" && marks.has(label.name)) return true;
  return false;
}

/** The marks a label's pill carries: a local branch's on a remote; undefined for any other label, and with no marks. */
export function marksOf(label: RefLabel, marks: RemoteMarks | null): BranchMarks | undefined {
  return marks === null || label.kind !== "Local" ? undefined : marks.get(label.name);
}

/**
 * The room a pill keeps after its name for the first `shown` of `marks` (all it carries when
 * not given): a gap and a mark each, then a gap and the count of kinds not shown (measured by
 * `text`, which remembers). Allocates nothing.
 */
export function marksRoom(marks: BranchMarks, text: { width(s: string): number }, shown = marks.kinds.length): number {
  const rest = marks.total - shown;
  return shown * (MARK_GAP + MARK_SIZE) + (rest > 0 ? MARK_GAP + text.width(MORE[rest]) : 0);
}

/** The prepared paths, made on first use. */
const prepared = new Map<HostKind, Path2D>();

function pathOf(kind: HostKind): Path2D {
  let path = prepared.get(kind);
  if (path === undefined) {
    path = new Path2D(kind === "other" ? SERVER_GLYPH : HOST_MARKS[kind]);
    prepared.set(kind, path);
  }
  return path;
}

/**
 * Draws the mark of `kind`, `MARK_SIZE` square, its left edge at `x` and centred on `cy`, in
 * `colour`: a known server's mark filled, the server glyph stroked as the panel's icons are.
 * Does nothing where there is no `Path2D` (a test's document).
 */
export function drawHostMark(ctx: CanvasRenderingContext2D, kind: HostKind, x: number, cy: number, colour: string) {
  if (typeof Path2D === "undefined") return;
  const path = pathOf(kind);
  ctx.save();
  ctx.translate(x, cy - MARK_SIZE / 2);
  if (kind === "other") {
    ctx.scale(MARK_SIZE / 16, MARK_SIZE / 16);
    ctx.strokeStyle = colour;
    ctx.lineWidth = 1.5;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    ctx.stroke(path);
  } else {
    ctx.scale(MARK_SIZE / 24, MARK_SIZE / 24);
    ctx.fillStyle = colour;
    ctx.fill(path);
  }
  ctx.restore();
}

/**
 * Draws the first `shown` of `marks` in a pill whose name ends where they start (`x`, the
 * first gap included), in the pill's text colour `colour`, then the count of kinds not shown
 * as text.
 */
export function drawMarks(ctx: CanvasRenderingContext2D, marks: BranchMarks, shown: number, x: number, cy: number, colour: string) {
  let at = x;
  for (let i = 0; i < shown; i++) {
    at += MARK_GAP;
    drawHostMark(ctx, marks.kinds[i], at, cy, colour);
    at += MARK_SIZE;
  }
  const rest = marks.total - shown;
  if (rest > 0) {
    ctx.fillStyle = colour;
    ctx.fillText(MORE[rest], at + MARK_GAP, cy);
  }
}

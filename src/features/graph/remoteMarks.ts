/**
 * What the graph's pills say about where a branch is, worked out once per references read
 * (`pillMarks`), never while drawing: the icons a local branch's pill carries when a
 * counterpart of it is on the same commit, which remote labels fold into such a pill on its
 * row, and the server icon each remote branch's own pill starts with; and what a hover card
 * and a spoken description say about where. Every local branch's pill starts with the local
 * mark (`drawLocalMark`), as a remote branch's starts with its server's. Each mark is prepared
 * once as a `Path2D`; a frame only looks labels up and fills or strokes prepared paths.
 */
import type { GraphRow, RefLabel, Refs_Serialize } from "../../ipc/bindings";
import { HOST_MARKS, LOCAL_GLYPH, SERVER_GLYPH } from "../icons/hostPaths";
import { oneLine } from "../oplog/text";
import { counterparts, serversOf, type Counterpart, type RemotePlace } from "../refs/branchRemotes";
import { remoteOf } from "../refs/remoteOf";
import type { HostKind } from "../remotes/host";

/** A mark's height and width in the pill, in CSS pixels. */
export const MARK_SIZE = 11;
/** Before each mark (and before the count), after the name. */
export const MARK_GAP = 3;
/** At most this many marks in a pill; then `+N`. */
const MOST = 3;
/** `+0`…`+4`, made once: the kinds of server a pill does not show (there are four kinds). */
const MORE = ["+0", "+1", "+2", "+3", "+4"];

/** What a local branch on the same commit as a counterpart carries. */
export type BranchMarks = {
  /** One per kind of server, in the order of its remotes, at most three. */
  kinds: readonly HostKind[];
  /** `+N` for the kinds left out; null when none is. */
  more: string | null;
  /** How many kinds of server, shown or not. */
  total: number;
  /** The card's lines: `On this computer`, then one per remote in order: `On origin (github.com)`, or `On NAME`. */
  where: readonly string[];
  /** For a screen reader, this computer first: `on this computer and origin`, `on this computer, origin and upstream`. */
  spoken: string;
};

/**
 * What every pill of one references read carries about remotes (`pillMarks`): built once per
 * read, looked up by name while drawing, compared with the read before (`sameMarks`).
 */
export type PillMarks = {
  /** Local branch → the marks its pill carries: only counterparts on the same commit id as the branch. */
  local: ReadonlyMap<string, BranchMarks>;
  /** Remote branch (full name, `origin/main`) → the local branches it folds into when their pill is on the same row. */
  foldsInto: ReadonlyMap<string, readonly string[]>;
  /** Remote label (full name) → its server's kind, for the icon its own pill starts with; the generic kind for a branch of no configured remote. */
  kindOf: ReadonlyMap<string, HostKind>;
};

/**
 * What the pills of `refs` carry; empty with no references. A counterpart is on the same
 * commit when both have the same commit id; a remote branch with none never is. A remote's
 * `HEAD` pointer (`origin/HEAD`) gets its kind and never folds.
 */
export function pillMarks(refs: Refs_Serialize | null): PillMarks {
  const local = new Map<string, BranchMarks>();
  const foldsInto = new Map<string, string[]>();
  const kindOf = new Map<string, HostKind>();
  if (refs === null) return { local, foldsInto, kindOf };
  const servers = serversOf(refs);
  for (const r of refs.remotes) {
    const owner = remoteOf(r.name, refs.remote_names);
    kindOf.set(r.name, owner === null ? "other" : servers.get(owner)!.kind);
  }
  const oids = new Map<string, string>();
  for (const b of refs.locals) oids.set(b.name, b.oid);
  for (const [name, all] of counterparts(refs, servers)) {
    const oid = oids.get(name);
    const same: Counterpart[] = [];
    for (const c of all) if (c.oid !== null && c.oid === oid && c.branch !== `${c.remote}/HEAD`) same.push(c);
    if (same.length === 0) continue;
    local.set(name, marksFor(same));
    for (const c of same) {
      const into = foldsInto.get(c.branch);
      if (into === undefined) foldsInto.set(c.branch, [name]);
      else into.push(name);
    }
  }
  return { local, foldsInto, kindOf };
}

/** What a branch on `places` (in order, at least one) carries. */
export function marksFor(places: readonly RemotePlace[]): BranchMarks {
  const kinds: HostKind[] = [];
  for (const p of places) if (!kinds.includes(p.server.kind)) kinds.push(p.server.kind);
  return {
    kinds: kinds.slice(0, MOST),
    more: kinds.length > MOST ? MORE[kinds.length - MOST] : null,
    total: kinds.length,
    where: [HERE, ...places.map(whereLine)],
    spoken: spokenPlaces([LOCAL, ...places.map((p) => p.remote)]),
  };
}

/** The card's line for the copy on this computer, before the remotes' lines. */
const HERE = "On this computer";
/** What a screen reader hears for the copy on this computer, before the remotes. */
const LOCAL = "this computer";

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
export function rowOnRemote(row: GraphRow, marks: PillMarks | null): boolean {
  if (marks === null || marks.local.size === 0) return false;
  for (const label of row.refs) if (label.kind === "Local" && marks.local.has(label.name)) return true;
  return false;
}

/** The marks a label's pill carries: a local branch's on the same commit as a counterpart; undefined for any other label, and with no marks. */
export function marksOf(label: RefLabel, marks: PillMarks | null): BranchMarks | undefined {
  return marks === null || label.kind !== "Local" ? undefined : marks.local.get(label.name);
}

/** Whether `label` (a Remote label) is left out on a row with these labels: it folds into a Local label present on the row. Allocates nothing. */
export function foldedOnRow(label: RefLabel, row: readonly RefLabel[], marks: PillMarks | null): boolean {
  if (marks === null || label.kind !== "Remote") return false;
  const into = marks.foldsInto.get(label.name);
  if (into === undefined) return false;
  for (const other of row) if (other.kind === "Local" && into.includes(other.name)) return true;
  return false;
}

/** The kind of server whose icon a remote label's pill starts with: the generic kind when the references do not say, and for any other label. */
export function remoteKind(label: RefLabel, marks: PillMarks | null): HostKind {
  return (label.kind === "Remote" && marks?.kindOf.get(label.name)) || "other";
}

/** The room a remote branch's pill keeps before its name for its server's icon: a mark and a gap. */
export const REMOTE_ROOM = MARK_SIZE + MARK_GAP;
/** The room a local branch's pill keeps before its name for the local mark: a mark and a gap, as a remote's. */
export const LOCAL_ROOM = MARK_SIZE + MARK_GAP;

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
/** The local mark's prepared path, made on first use. */
let localPath: Path2D | null = null;

/** The prepared path of `kind`'s mark: made once per kind, on first use, then reused by every frame. */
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
  if (kind === "other") {
    strokeGlyph(ctx, path, x, cy, colour);
    return;
  }
  ctx.save();
  ctx.translate(x, cy - MARK_SIZE / 2);
  ctx.scale(MARK_SIZE / 24, MARK_SIZE / 24);
  ctx.fillStyle = colour;
  ctx.fill(path);
  ctx.restore();
}

/**
 * Draws the local mark (this computer), `MARK_SIZE` square, its left edge at `x` and centred
 * on `cy`, stroked in `colour` as the panel's `LocalIcon` is. Its path is made on first use,
 * then reused by every frame. Does nothing where there is no `Path2D` (a test's document).
 */
export function drawLocalMark(ctx: CanvasRenderingContext2D, x: number, cy: number, colour: string) {
  if (typeof Path2D === "undefined") return;
  if (localPath === null) localPath = new Path2D(LOCAL_GLYPH);
  strokeGlyph(ctx, localPath, x, cy, colour);
}

/** Strokes one of the app's own 16 px glyphs at `MARK_SIZE`, as `icons.tsx` draws them: 1.5 px, round caps and joins. */
function strokeGlyph(ctx: CanvasRenderingContext2D, path: Path2D, x: number, cy: number, colour: string) {
  ctx.save();
  ctx.translate(x, cy - MARK_SIZE / 2);
  ctx.scale(MARK_SIZE / 16, MARK_SIZE / 16);
  ctx.strokeStyle = colour;
  ctx.lineWidth = 1.5;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.stroke(path);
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

/** Whether two sets of pill marks draw, fold and say the same: every map entry, field by field. */
export function sameMarks(a: PillMarks | null, b: PillMarks | null): boolean {
  if (a === null || b === null) return a === b;
  return (
    sameMap(a.local, b.local, sameBranchMarks) &&
    sameMap(a.foldsInto, b.foldsInto, sameList) &&
    sameMap(a.kindOf, b.kindOf, (x, y) => x === y)
  );
}

/** Whether two maps have the same keys, each with values `same` judges equal. */
function sameMap<T>(a: ReadonlyMap<string, T>, b: ReadonlyMap<string, T>, same: (x: T, y: T) => boolean): boolean {
  if (a.size !== b.size) return false;
  for (const [key, x] of a) {
    const y = b.get(key);
    if (y === undefined || !same(x, y)) return false;
  }
  return true;
}

/** Whether two lists hold the same items, by identity, in the same order. */
function sameList<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** Whether two branches' marks draw and say the same, field by field. */
function sameBranchMarks(a: BranchMarks, b: BranchMarks): boolean {
  return a.more === b.more && a.total === b.total && a.spoken === b.spoken && sameList(a.kinds, b.kinds) && sameList(a.where, b.where);
}

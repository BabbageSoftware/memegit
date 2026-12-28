/**
 * The graph's frame with every local branch carrying marks against the same graph without, and
 * with every row too crowded for its local marks (laid out twice).
 * The timing runs only when asked (`MEMEGIT_PERF=1`), as a measurement, never a gate:
 *
 *   MEMEGIT_PERF=1 NODE_OPTIONS=--expose-gc npx vitest run src/features/graph/remoteMarks.perf.test.ts
 *
 * What always runs: a frame makes no `Path2D` after the first and works out no marks; with
 * 1,000 rows of labels in view, a frame, the hit test and the hidden count allocate no map,
 * set or array and work out no marks, rows laid out a second time without local marks included.
 */
import { afterEach, expect, test, vi } from "vitest";
import type { GraphRow, RefLabel } from "../../ipc/bindings";
import { drawGraph, hiddenLabels, labelAt, ROW_HEIGHT, TextFitter, type DrawInput } from "./draw";
import { marksFor, type PillMarks } from "./remoteMarks";

const calls = vi.hoisted(() => ({ pillMarks: 0 }));
vi.mock("./remoteMarks", async (original) => {
  const real = await original<typeof import("./remoteMarks")>();
  return {
    ...real,
    pillMarks: (...args: Parameters<typeof real.pillMarks>) => {
      calls.pillMarks++;
      return real.pillMarks(...args);
    },
  };
});

const ROWS = 40;
const github = { remote: "origin", server: { kind: "github" as const, host: "github.com" } };
const other = { remote: "mirror", server: { kind: "other" as const, host: "git.example.com" } };

function rows(): GraphRow[] {
  return Array.from({ length: ROWS }, (_, i) => {
    const refs: RefLabel[] = [
      { name: `feature/branch-${i}`, kind: "Local" },
      { name: `fix-${i}`, kind: "Local" },
      { name: `origin/feature/branch-${i}`, kind: "Remote" },
    ];
    return { oid: String(i).padStart(40, "0"), lane: i % 3, color: i % 3, edges: [{ from: i % 3, to: i % 3, color: i % 3 }], is_merge: false, summary: `summary ${i}`, author: "ana", time: 0, refs };
  });
}

/** Rows of three short local branches and a tag: at 140 px each fits only without its local marks, so it is laid out twice. */
function crowdedRows(count = ROWS): GraphRow[] {
  return Array.from({ length: count }, (_, i) => ({
    ...rows()[i % ROWS],
    oid: String(i).padStart(40, "0"),
    refs: [
      { name: "main", kind: "Local" },
      { name: "dev", kind: "Local" },
      { name: "fix", kind: "Local" },
      { name: `v${i % 10}`, kind: "Tag" },
    ],
  }));
}

/** Rows whose labels all fit with their local marks at 360 px: the representative frame, laid out once a row. */
function fittingRows(): GraphRow[] {
  return Array.from({ length: ROWS }, (_, i) => ({
    ...rows()[i],
    refs: [
      { name: `fix-${i}`, kind: "Local" },
      { name: `dev-${i}`, kind: "Local" },
      { name: `v${i}`, kind: "Tag" },
    ],
  }));
}

function everyBranchMarked(rows = ROWS): PillMarks {
  const local = new Map();
  const foldsInto = new Map<string, string[]>();
  const kindOf = new Map<string, "github">();
  for (let i = 0; i < rows; i++) {
    local.set(`feature/branch-${i}`, marksFor([github]));
    local.set(`fix-${i}`, marksFor([github, other]));
    foldsInto.set(`origin/feature/branch-${i}`, [`feature/branch-${i}`]);
    kindOf.set(`origin/feature/branch-${i}`, "github");
    kindOf.set(`origin/fix-${i}`, "github");
  }
  return { local, foldsInto, kindOf };
}

/** A canvas whose every call does nothing, as cheap as a stand-in can be. */
function quietCtx(): CanvasRenderingContext2D {
  const noop = () => {};
  const ctx: Record<string, unknown> = { measureText: (s: string) => ({ width: s.length * 7 }) };
  for (const name of ["setTransform", "clearRect", "fillRect", "save", "restore", "beginPath", "rect", "clip", "fill", "stroke", "moveTo", "lineTo", "bezierCurveTo", "arc", "roundRect", "fillText", "setLineDash", "translate", "scale"]) ctx[name] = noop;
  return ctx as unknown as CanvasRenderingContext2D;
}

function input(marks: PillMarks | null, data: GraphRow[]): DrawInput {
  return {
    ctx: quietCtx(),
    width: 1200,
    height: data.length * ROW_HEIGHT,
    dpr: 2,
    scrollTop: 0,
    rowCount: data.length,
    row: (i) => data[i],
    selectedOid: null,
    run: null,
    theme: { bg: "#000", fg: "#fff", muted: "#888", accent: "#08f", selection: "#222", lanes: ["#f00", "#0f0", "#00f"], font: "13px x" },
    lanes: 3,
    now: 0,
    text: new TextFitter(),
    ghost: null,
    refsWidth: 360,
    current: null,
    target: null,
    marks,
  };
}

afterEach(() => vi.unstubAllGlobals());

test("after the first frame, a frame with every branch marked makes no Path2D", () => {
  let made = 0;
  vi.stubGlobal(
    "Path2D",
    class {
      constructor() {
        made++;
      }
    },
  );
  const frame = input(everyBranchMarked(), rows());
  drawGraph(frame);
  const first = made;
  expect(first).toBeLessThanOrEqual(4);
  for (let i = 0; i < 100; i++) drawGraph(frame);
  expect(made).toBe(first);
});

test("with 1,000 rows of labels, folded and not, placing them allocates no map, set or array and works out no marks", () => {
  const COUNT = 1000;
  const data: GraphRow[] = Array.from({ length: COUNT }, (_, i) => ({
    oid: String(i).padStart(40, "0"),
    lane: 0,
    color: 0,
    edges: [],
    is_merge: false,
    summary: `summary ${i}`,
    author: "ana",
    time: 0,
    refs: [
      { name: `feature/branch-${i}`, kind: "Local" },
      // Folded into the pill before it.
      { name: `origin/feature/branch-${i}`, kind: "Remote" },
      // Its own pill, with its server's icon.
      { name: `origin/fix-${i}`, kind: "Remote" },
      { name: `v${i}`, kind: "Tag" },
    ],
  }));
  const marks = everyBranchMarked(COUNT);
  let paths = 0;
  vi.stubGlobal(
    "Path2D",
    class {
      constructor() {
        paths++;
      }
    },
  );
  const frame = input(marks, data);
  const text = frame.text;
  const crowded = crowdedRows(COUNT);
  const placeAll = () => {
    for (const r of data) {
      hiddenLabels(r, 360, null, text, marks);
      labelAt(r, 100, 360, null, null, text, marks);
    }
    // At 140 px these rows fit only without their local marks: each is laid out a second time.
    for (const r of crowded) {
      hiddenLabels(r, 140, null, text, marks);
      labelAt(r, 60, 140, null, null, text, marks);
    }
  };
  // The first frame and the first pass measure and remember the texts and prepare the paths.
  drawGraph(frame);
  placeAll();
  const first = paths;
  const before = calls.pillMarks;
  // From here on, count every map, set and array made.
  let made = 0;
  const RealMap = Map;
  const RealSet = Set;
  const RealArray = Array;
  vi.stubGlobal(
    "Map",
    class<K, V> extends RealMap<K, V> {
      constructor(entries?: Iterable<readonly [K, V]> | null) {
        super(entries);
        made++;
      }
    },
  );
  vi.stubGlobal(
    "Set",
    class<T> extends RealSet<T> {
      constructor(values?: Iterable<T> | null) {
        super(values);
        made++;
      }
    },
  );
  const spies = (["slice", "map", "filter", "concat"] as const).map((name) => vi.spyOn(RealArray.prototype, name));
  placeAll();
  const allocated = made + spies.reduce((n, s) => n + s.mock.calls.length, 0);
  for (const s of spies) s.mockRestore();
  vi.stubGlobal("Map", RealMap);
  vi.stubGlobal("Set", RealSet);
  expect(allocated).toBe(0);
  for (let i = 0; i < 10; i++) drawGraph(frame);
  expect(paths).toBe(first);
  expect(calls.pillMarks).toBe(before);
});

test.skipIf(!process.env.MEMEGIT_PERF)("measure: a frame with every local branch marked against the same frame without", () => {
  vi.stubGlobal("Path2D", class {});
  const data = rows();
  const plain = input(null, data);
  const marked = input(everyBranchMarked(), data);
  const gc = (globalThis as { gc?: () => void }).gc;
  const run = (frame: DrawInput, n: number) => {
    for (let i = 0; i < 200; i++) drawGraph(frame);
    gc?.();
    const heap = process.memoryUsage().heapUsed;
    const start = performance.now();
    for (let i = 0; i < n; i++) drawGraph(frame);
    const ms = (performance.now() - start) / n;
    const grown = process.memoryUsage().heapUsed - heap;
    return { ms, bytesPerFrame: grown / n };
  };
  // Every row too crowded for its local marks at 140 px: each is laid out twice.
  const crowded = { ...input(null, crowdedRows()), refsWidth: 140 };
  const N = 5000;
  // Every row fits with its local marks: one layout a row.
  const fit = input(null, fittingRows());
  const results: Record<string, { ms: number; bytesPerFrame: number }[]> = { fit: [], plain: [], marked: [], crowded: [] };
  for (let round = 0; round < 3; round++) {
    results.fit.push(run(fit, N));
    results.plain.push(run(plain, N));
    results.marked.push(run(marked, N));
    results.crowded.push(run(crowded, N));
  }
  const best = (r: { ms: number }[]) => Math.min(...r.map((x) => x.ms));
  console.log(
    `graph frame, ${ROWS} rows: fitting ${best(results.fit).toFixed(4)} ms (rounds ${results.fit.map((r) => r.ms.toFixed(4)).join("/")}); ` +
      `${ROWS * 2} local branches marked (${ROWS * 3} marks): ` +
      `plain (each row hides its remote: both layouts) ${best(results.plain).toFixed(4)} ms, marked ${best(results.marked).toFixed(4)} ms ` +
      `(rounds plain ${results.plain.map((r) => r.ms.toFixed(4)).join("/")}, marked ${results.marked.map((r) => r.ms.toFixed(4)).join("/")}); ` +
      `crowded at 140 px ${best(results.crowded).toFixed(4)} ms (rounds ${results.crowded.map((r) => r.ms.toFixed(4)).join("/")}); ` +
      `heap growth per frame fitting ${results.fit.map((r) => r.bytesPerFrame.toFixed(0)).join("/")} B, plain ${results.plain.map((r) => r.bytesPerFrame.toFixed(0)).join("/")} B, marked ${results.marked.map((r) => r.bytesPerFrame.toFixed(0)).join("/")} B, crowded ${results.crowded.map((r) => r.bytesPerFrame.toFixed(0)).join("/")} B${gc ? "" : " (no gc: run with NODE_OPTIONS=--expose-gc)"}`,
  );
  expect(best(results.marked)).toBeGreaterThan(0);
});

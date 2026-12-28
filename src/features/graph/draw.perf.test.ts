/**
 * The cost of a graph frame's text: 40 rows drawn 10,000 times, each with a subject long enough
 * to be cut, an author and a date (half of them older than four weeks). The timing runs only
 * when asked (`PERSEUS_PERF=1`), as a measurement, never a gate:
 *
 *   PERSEUS_PERF=1 npx vitest run src/features/graph/draw.perf.test.ts
 *
 * What always runs: a frame drawn again over the same rows draws the same texts.
 */
import { expect, test } from "vitest";
import type { GraphRow } from "../../ipc/bindings";
import { drawGraph, ROW_HEIGHT, TextFitter, type DrawInput } from "./draw";

const ROWS = 40;
const FRAMES = 10_000;
const NOW = 2_000_000_000;

const rows: GraphRow[] = Array.from({ length: ROWS }, (_, i) => ({
  oid: String(i).padStart(40, "0"),
  lane: i % 3,
  color: i % 3,
  edges: [{ from: i % 3, to: i % 3, color: i % 3 }],
  is_merge: false,
  summary: `fix(graph): a subject long enough to be cut at the column's edge, number ${i}, with more words after it`.repeat(2),
  author: `Ana Author ${i}`,
  // Rows 0-19 within the last day; rows 20-39 years ago.
  time: i < 20 ? NOW - i * 3000 : 1_000_000_000 + i * 86_400,
  refs: [],
}));

function input(texts: string[] | null): DrawInput {
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "fillText") return texts ? (s: string) => texts.push(s) : () => {};
        return () => {};
      },
      set: () => true,
    },
  ) as unknown as CanvasRenderingContext2D;
  return {
    ctx,
    width: 900,
    height: ROWS * ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: ROWS,
    row: (i) => rows[i],
    selectedOid: null,
    run: null,
    theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: ["", "", ""], font: "13px x" },
    lanes: 3,
    now: NOW,
    text: new TextFitter(),
    ghost: null,
    refsWidth: 160,
    current: null,
    target: null,
  };
}

test("a frame drawn again over the same rows draws the same texts", () => {
  const a: string[] = [];
  const b: string[] = [];
  const first = input(a);
  drawGraph(first);
  drawGraph({ ...input(b), text: first.text });
  expect(b).toEqual(a);
});

test.skipIf(!process.env.PERSEUS_PERF)("40 rows × 10,000 frames", () => {
  const frame = input(null);
  for (let i = 0; i < 500; i++) drawGraph(frame);
  const runs: number[] = [];
  for (let run = 0; run < 5; run++) {
    const start = performance.now();
    for (let i = 0; i < FRAMES; i++) drawGraph(frame);
    runs.push(performance.now() - start);
  }
  runs.sort((x, y) => x - y);
  console.log(`drawGraph 40 rows × ${FRAMES} frames: median ${runs[2].toFixed(1)} ms, best ${runs[0].toFixed(1)} ms (5 runs)`);
});

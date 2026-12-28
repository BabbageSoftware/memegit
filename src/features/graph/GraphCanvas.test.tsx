/**
 * Tests of the commit graph component (`GraphCanvas.tsx`) against stand-in core commands and
 * a stand-in canvas: rows asked for, generations followed, selection, keys, reveals, scopes,
 * runs, sweeps, drags, menus, the hover card and the end line.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi, type Mock } from "vitest";
import { resetViews } from "../layout/viewState";
import type { GraphLength_Serialize, GraphProgress, GraphRow, RefLabel, Refs_Serialize, RunCommit, RunTo } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  graphSetScope: vi.fn(),
  graphRun: vi.fn(),
  forecast: vi.fn(),
}));
const measure = vi.hoisted(() => ({ markFirstGraphRows: vi.fn(), scrollIfMeasuring: vi.fn() }));
vi.mock("../../measure/measure", () => measure);
const notice = vi.hoisted(() => ({ notifyError: vi.fn(), notifyInfo: vi.fn() }));
vi.mock("../oplog/Notice", () => notice);
const progress = vi.hoisted(() => ({ listeners: [] as ((e: { payload: GraphProgress }) => void)[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    graphProgress: {
      listen: (cb: (e: { payload: GraphProgress }) => void) => {
        progress.listeners.push(cb);
        return Promise.resolve(() => {});
      },
    },
  },
}));

import { createRef, useState, type ComponentProps } from "react";
import type { Forecast } from "../../ipc/bindings";
import { showGhost } from "../ghost/ghostStore";
import { GraphCanvas, type GraphHandle } from "./GraphCanvas";
import { currentDrag, dropAt, setDropTarget, type DragSource, type DropAt } from "../drag/drag";
import { drawGraph, graphColumnWidth, labelAt, ROW_HEIGHT, TextFitter, type DrawInput } from "./draw";
import { PAGE_SIZE } from "./rowCache";
import { idsOf, type Run } from "./run";
import { setOsForTests } from "../../platform";

function row(index: number, tag = ""): GraphRow {
  return {
    oid: `${tag}${String(index).padStart(40, "0")}`.slice(-40),
    lane: 0,
    color: 0,
    edges: [{ from: 0, to: 0, color: 0 }],
    is_merge: false,
    summary: `summary ${tag}${index}`,
    author: "ana",
    time: 0,
    refs: [],
  };
}

/** The graph the fake core serves. */
let core: {
  generation: number;
  rowAt: (i: number) => GraphRow;
  indexOf: (oid: string) => number | null;
  /** Whether the walk reached the commit and stopped at its limit before loading it. */
  pastLimit?: (oid: string) => boolean;
  /** Whether the commit has no row because of the graph's scope. */
  outsideScope?: (oid: string) => boolean;
  /** Whether the graph answering is being replaced by the exact walk. */
  needsExact?: boolean;
  /** What `graph_run` answers; every row between the two ends (one line) when not given. */
  runFor?: (anchor: string, to: RunTo) => { commits: RunCommit[]; capped: boolean };
  /** Whether the core's walk has ended, as `graph_run` says at the time it answers (true when not given). */
  complete?: boolean;
};
const plainIndex = (oid: string) => (/^\d{40}$/.test(oid) ? Number(oid) : null);

/** What `graph_len` answers: a complete graph of 100,000 rows in All unless told otherwise. */
function len(over: Partial<GraphLength_Serialize> = {}): GraphLength_Serialize {
  return { generation: 0, known: 100_000, complete: true, truncated: false, scope: "All", limit: 100_000, email: null, ...over };
}

/** What the canvas showed in the last frame. */
let texts: string[] = [];
const shown = (s: string) => texts.some((t) => t.includes(s));

const VIEWPORT = 600;
let frames: FrameRequestCallback[] = [];
async function frame() {
  await act(async () => {
    const run = frames;
    frames = [];
    for (const cb of run) cb(performance.now());
    await new Promise((r) => setTimeout(r, 0));
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  progress.listeners = [];
  frames = [];
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(VIEWPORT);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "clearRect") return () => (texts = []);
        if (name === "fillText") return (s: string) => texts.push(s);
        return () => {};
      },
      set: () => true,
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  commands.graphLen.mockResolvedValue(len());
  texts = [];
  core = { generation: 0, rowAt: (i) => row(i), indexOf: plainIndex };
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({
      generation: core.generation,
      rows: Array.from({ length: Math.max(0, Math.min(end, 100_000) - start) }, (_, i) => core.rowAt(start + i)),
    }),
  );
  commands.graphIndexOf.mockImplementation((_id: number, oid: string) =>
    Promise.resolve({
      generation: core.generation,
      index: core.indexOf(oid),
      past_limit: core.pastLimit?.(oid) ?? false,
      outside_scope: core.outsideScope?.(oid) ?? false,
      needs_exact: core.needsExact ?? false,
    }),
  );
  commands.graphRun.mockImplementation((_id: number, anchor: string, to: RunTo) =>
    Promise.resolve({ generation: core.generation, ...(core.runFor ?? lineRun)(anchor, to), complete: core.complete ?? true }),
  );
});

/** Row `index` of the stub as a commit of a run. */
const runCommit = (index: number): RunCommit => {
  const r = core.rowAt(index);
  return { oid: r.oid, row: index, summary: r.summary, author: r.author, time: r.time, is_merge: r.is_merge };
};

/** A run as the core answers it when every row is on one line: every row between the anchor and the target, at most 200. */
function lineRun(anchor: string, to: RunTo): { commits: RunCommit[]; capped: boolean } {
  const a = core.indexOf(anchor);
  if (a === null) return { commits: [], capped: false };
  const at = (oid: string) => core.indexOf(oid) ?? a;
  const target = Math.max(0, to.Row !== undefined ? at(to.Row) : to.Older !== undefined ? at(to.Older) + 1 : at(to.Newer!) - 1);
  const capped = Math.abs(target - a) >= 200;
  const [lo, hi] = target >= a ? [a, Math.min(target, a + 199)] : [Math.max(target, a - 199), a];
  return { commits: Array.from({ length: hi - lo + 1 }, (_, i) => runCommit(lo + i)), capped };
}
afterEach(() => {
  resetViews();
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** The live region assistive technology reads the selected commit from. */
const liveText = () => document.getElementById(screen.getByLabelText("Commit graph").getAttribute("aria-describedby")!)!.textContent;

const ranges = () => commands.graphRows.mock.calls.map(([, s, e]) => [s, e]).sort((a, b) => a[0] - b[0]);

test("GraphCanvas asks only for rows in the viewport plus look-ahead", async () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  expect(ranges()).toEqual([
    [0, PAGE_SIZE],
    [PAGE_SIZE, 2 * PAGE_SIZE],
  ]);
  expect(commands.graphRows.mock.calls.every(([id]) => id === 3)).toBe(true);

  // Far down the history: the page under the viewport and one either side.
  const scroller = screen.getByLabelText("Commit graph");
  commands.graphRows.mockClear();
  scroller.scrollTop = 50 * PAGE_SIZE * ROW_HEIGHT + 100;
  fireEvent.scroll(scroller);
  await frame();
  expect(ranges()).toEqual([
    [49 * PAGE_SIZE, 50 * PAGE_SIZE],
    [50 * PAGE_SIZE, 51 * PAGE_SIZE],
    [51 * PAGE_SIZE, 52 * PAGE_SIZE],
  ]);
});

test("clicking a row calls onSelect with its oid", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await frame();
  fireEvent.click(screen.getByLabelText("Commit graph"), { clientY: 2 * ROW_HEIGHT + 5 });
  expect(onSelect).toHaveBeenCalledWith(row(2).oid);
});

test("blank rows are counted on the scroll element and the first real rows are marked", async () => {
  const releases: (() => void)[] = [];
  commands.graphRows.mockImplementation(
    (_id: number, start: number, end: number) =>
      new Promise((resolve) => {
        releases.push(() => resolve({ generation: 0, rows: Array.from({ length: end - start }, (_, i) => row(start + i)) }));
      }),
  );
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  const scroller = screen.getByLabelText("Commit graph");
  await frame();
  await frame();
  const blank = Number(scroller.dataset.blankRowsTotal);
  expect(blank).toBeGreaterThanOrEqual(VIEWPORT / ROW_HEIGHT);
  expect(measure.markFirstGraphRows).not.toHaveBeenCalled();
  await act(async () => releases.forEach((r) => r()));
  await frame();
  await frame();
  await frame();
  expect(Number(scroller.dataset.blankRowsTotal)).toBe(blank);
  expect(measure.markFirstGraphRows).toHaveBeenCalledTimes(1);
  // The graph is complete and drawn: measurement mode may now scroll it.
  expect(measure.scrollIfMeasuring).toHaveBeenCalledWith(scroller);
});

test("Down moves the selection and the selected summary is announced", async () => {
  const onSelect = vi.fn();
  const { rerender } = render(<GraphCanvas repoId={3} selectedOid={row(4).oid} onSelect={onSelect} />);
  await frame();
  await frame();
  await frame();
  fireEvent.keyDown(screen.getByLabelText("Commit graph"), { key: "ArrowDown" });
  expect(onSelect).toHaveBeenCalledWith(row(5).oid);
  rerender(<GraphCanvas repoId={3} selectedOid={row(5).oid} onSelect={onSelect} />);
  await frame();
  expect(liveText()).toContain("summary 5");
});

/** The core replaces the graph and says so; `info` overrides the scope, limit and e-mail. */
async function replaceGraph(
  generation: number,
  known = 100_000,
  complete = true,
  truncated = false,
  info: Partial<Pick<GraphProgress, "scope" | "limit" | "email">> = {},
) {
  await act(async () => {
    for (const l of progress.listeners)
      l({ payload: { id: 3, generation, known, complete, truncated, scope: "All", limit: 100_000, email: null, ...info } });
  });
}

test("a new generation refetches the range in view; the old rows stay drawn until the new ones arrive", async () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(shown("summary 3")).toBe(true);
  const scroller = screen.getByLabelText("Commit graph");
  const blank = Number(scroller.dataset.blankRowsTotal);

  // The new graph's rows are held back by the core for now.
  const held: (() => void)[] = [];
  commands.graphRows.mockClear();
  commands.graphRows.mockImplementation(
    (_id: number, start: number, end: number) =>
      new Promise((resolve) =>
        held.push(() =>
          resolve({ generation: 1, rows: Array.from({ length: end - start }, (_, i) => row(start + i, "n")) }),
        ),
      ),
  );
  await replaceGraph(1);
  await frame();
  await frame();
  expect(ranges()).toEqual([
    [0, PAGE_SIZE],
    [PAGE_SIZE, 2 * PAGE_SIZE],
  ]);
  // No blank flash: the old graph is still drawn, and only the old graph.
  expect(shown("summary 3")).toBe(true);
  expect(shown("summary n")).toBe(false);
  expect(Number(scroller.dataset.blankRowsTotal)).toBe(blank);

  await act(async () => held.forEach((r) => r()));
  await frame();
  expect(shown("summary n3")).toBe(true);
  expect(shown("summary 3")).toBe(false);
  expect(Number(scroller.dataset.blankRowsTotal)).toBe(blank);
});

/**
 * Scrolled to row `top`, then the core replaces the graph with one whose row i is commit
 * i + 500; of its pages only those `served` answer, the others are held.
 */
async function replacedUnderView(top: number, served: (page: number) => boolean, onSelect: (oid: string | null) => void) {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = top * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  core = { generation: 1, rowAt: (i) => row(i + 500), indexOf: (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! - 500) };
  commands.graphLen.mockResolvedValue(len({ generation: 1 }));
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    served(start / PAGE_SIZE)
      ? Promise.resolve({ generation: 1, rows: Array.from({ length: end - start }, (_, i) => row(start + i + 500)) })
      : new Promise(() => {}),
  );
  await replaceGraph(1);
  await frame();
  await frame();
  return scroller;
}

test("while the graph before is still drawn, a click selects the row drawn under it, not the new graph's row at that number", async () => {
  const onSelect = vi.fn();
  // The view spans pages 0 and 1; the new graph's page 0 has arrived, its page 1 has not.
  const scroller = await replacedUnderView(190, (page) => page === 0, onSelect);
  expect(shown("summary 195")).toBe(true);
  fireEvent.click(scroller, { clientY: 5 * ROW_HEIGHT + 2 });
  expect(onSelect).toHaveBeenCalledWith(row(195).oid);
  expect(onSelect).not.toHaveBeenCalledWith(row(695).oid);
});

test("while the graph before is still drawn and none of the new graph's rows have arrived, a click and a key still select the rows drawn", async () => {
  const onSelect = vi.fn();
  const scroller = await replacedUnderView(0, () => false, onSelect);
  expect(shown("summary 3")).toBe(true);
  fireEvent.click(scroller, { clientY: 3 * ROW_HEIGHT + 2 });
  expect(onSelect).toHaveBeenLastCalledWith(row(3).oid);
  fireEvent.keyDown(scroller, { key: "ArrowDown" });
  expect(onSelect).toHaveBeenLastCalledWith(row(4).oid);
});

test("Down after scrolling far from the selection asks for the next row and selects it", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(4).oid} onSelect={onSelect} />);
  await frame();
  await frame();
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  // Far enough, twice, that the selection's page leaves memory.
  for (const at of [FAR, FAR / 2]) {
    scroller.scrollTop = at * ROW_HEIGHT;
    fireEvent.scroll(scroller);
    await frame();
    await frame();
  }
  commands.graphRows.mockClear();
  fireEvent.keyDown(scroller, { key: "ArrowDown" });
  await act(async () => {});
  expect(commands.graphRows).toHaveBeenCalledWith(3, 5, 6);
  expect(onSelect).toHaveBeenCalledWith(row(5).oid);
  expect(scroller.scrollTop).toBe(5 * ROW_HEIGHT);
});

test("a reply from an older generation is never drawn", async () => {
  core.generation = 2;
  commands.graphLen.mockResolvedValue({ generation: 2, known: 100_000, complete: true });
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({ generation: 1, rows: Array.from({ length: end - start }, (_, i) => row(start + i, "o")) }),
  );
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(shown("summary o")).toBe(false);
});

test("the selection survives a new generation through graph_index_of", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} />);
  await frame();
  await frame();
  // In the new graph the selected commit sits at row 7.
  core = {
    generation: 1,
    rowAt: (i) => (i === 7 ? row(2) : row(i, "f")),
    indexOf: (oid) => (oid === row(2).oid ? 7 : null),
  };
  commands.graphIndexOf.mockClear();
  await replaceGraph(1);
  await frame();
  await frame();
  expect(commands.graphIndexOf).toHaveBeenCalledWith(3, row(2).oid);
  expect(onSelect).not.toHaveBeenCalled();
  expect(liveText()).toContain("summary 2");
  // Down moves from the commit's new row.
  fireEvent.keyDown(screen.getByLabelText("Commit graph"), { key: "ArrowDown" });
  expect(onSelect).toHaveBeenCalledWith(row(8, "f").oid);
});

test("a selected commit that is gone after a new generation is deselected", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} />);
  await frame();
  core = { generation: 1, rowAt: (i) => row(i, "f"), indexOf: () => null };
  // Still being laid out: the commit may yet appear.
  await replaceGraph(1, 600, false);
  await frame();
  expect(onSelect).not.toHaveBeenCalled();
  await replaceGraph(1, 100_000, true);
  await frame();
  expect(onSelect).toHaveBeenCalledWith(null);
});

test("a search match's row asked for in one graph, answered after a newer graph replaced it, selects nothing and shows nothing", async () => {
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await frame();
  // Row 5,000 of graph 0 is not in memory: showRow asks for it, and the core holds the answer.
  let answer!: () => void;
  commands.graphRows.mockImplementationOnce(
    (_id: number, start: number, end: number) =>
      new Promise((resolve) =>
        (answer = () =>
          resolve({ generation: core.generation, rows: Array.from({ length: end - start }, (_, i) => core.rowAt(start + i)) })),
      ),
  );
  await act(async () => handle.current!.showRow(5000, 0));
  expect(commands.graphRows).toHaveBeenCalledWith(3, 5000, 5001);
  // Graph 1 replaces it, with another commit at that row; the held answer comes from graph 1.
  core = { generation: 1, rowAt: (i) => row(i + 7), indexOf: () => null };
  await replaceGraph(1);
  await act(async () => answer());
  await frame();
  await frame();
  expect(onSelect).not.toHaveBeenCalled();
  expect(liveText()).not.toContain("summary 5007");
  // One ask for the missing row, as before.
  expect(commands.graphRows.mock.calls.filter(([, s, e]) => s === 5000 && e === 5001)).toHaveLength(1);
});

test("an answer of no row computed while the walk ran, arriving after the walk completed, is asked again: the selection stays", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} />);
  await frame();
  await frame();
  core = { generation: 1, rowAt: (i) => (i === 700 ? row(2) : row(i + 1000)), indexOf: (oid) => (oid === row(2).oid ? 700 : null) };
  // The first answer was computed while the walk had not reached the commit; it arrives late.
  let late!: () => void;
  commands.graphIndexOf.mockImplementationOnce(
    () => new Promise((resolve) => (late = () => resolve({ generation: 1, index: null, past_limit: false, outside_scope: false }))),
  );
  await replaceGraph(1, 600, false);
  await replaceGraph(1, 100_000, true);
  await act(async () => late());
  await frame();
  await frame();
  expect(onSelect).not.toHaveBeenCalledWith(null);
  expect(liveText()).toContain("summary 2");
});

test("reveal scrolls to a commit, waiting for the walk to reach it", async () => {
  const handle = createRef<GraphHandle>();
  commands.graphLen.mockResolvedValue({ generation: 0, known: 1000, complete: false });
  core.indexOf = () => null;
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  await act(async () => handle.current!.reveal(row(40_000).oid));
  expect(scroller.scrollTop).toBe(0);
  // The walk reaches it.
  core.indexOf = plainIndex;
  await replaceGraph(0, 50_000, false);
  await frame();
  expect(scroller.scrollTop).toBe(40_000 * ROW_HEIGHT - VIEWPORT / 2);
  // Revealing the same commit again after scrolling away goes back to it.
  scroller.scrollTop = 0;
  await act(async () => handle.current!.reveal(row(40_000).oid));
  expect(scroller.scrollTop).toBe(40_000 * ROW_HEIGHT - VIEWPORT / 2);
});

test("reveal does nothing for a commit the completed walk never reached", async () => {
  const handle = createRef<GraphHandle>();
  core.indexOf = () => null;
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await act(async () => handle.current!.reveal("f".repeat(40)));
  await replaceGraph(0, 100_000, true);
  expect(screen.getByLabelText("Commit graph").scrollTop).toBe(0);
});

test("a reveal on a complete graph the exact walk replaces waits for it, then shows the commit", async () => {
  const handle = createRef<GraphHandle>();
  const onSelect = vi.fn();
  core.indexOf = () => null;
  core.needsExact = true;
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await act(async () => handle.current!.reveal(row(40_000).oid));
  await frame();
  // Not given up: the next graph is asked again.
  expect(onSelect).not.toHaveBeenCalled();
  core = { generation: 1, rowAt: (i) => row(i), indexOf: plainIndex };
  await replaceGraph(1, 100_000, true);
  await frame();
  expect(onSelect).toHaveBeenCalledWith(row(40_000).oid);
  expect(screen.getByLabelText("Commit graph").scrollTop).toBe(40_000 * ROW_HEIGHT - VIEWPORT / 2);
});

test("progress of another repository is ignored", async () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  commands.graphRows.mockClear();
  await act(async () => {
    for (const l of progress.listeners) l({ payload: { id: 4, generation: 9, known: 5, complete: true, truncated: false, scope: "All", limit: 1000, email: null } });
  });
  await frame();
  expect(commands.graphRows).not.toHaveBeenCalled();
});

const spacerHeight = () => (screen.getByLabelText("Commit graph").firstElementChild as HTMLElement).style.height;
const FAR = 50_000;

/** Renders the graph scrolled to row FAR with the first graph's rows drawn there. */
async function scrolledFar() {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = FAR * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  return scroller;
}

/** From now on the core serves generation 1, rows tagged "n", `known` of them. */
function serveNew(known: number) {
  core = { generation: 1, rowAt: (i) => row(i, "n"), indexOf: () => null };
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({
      generation: 1,
      rows: Array.from({ length: Math.max(0, Math.min(end, known) - start) }, (_, i) => row(start + i, "n")),
    }),
  );
}

test("a new graph still walking above the position keeps the old rows and the scroll position", async () => {
  const scroller = await scrolledFar();
  expect(shown(`summary ${FAR}`)).toBe(true);
  serveNew(1000);
  await replaceGraph(1, 1000, false);
  for (let i = 0; i < 3; i++) await frame();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
  expect(spacerHeight()).toBe(`${100_000 * ROW_HEIGHT}px`);
  expect(shown(`summary ${FAR}`)).toBe(true);
  serveNew(3000);
  await replaceGraph(1, 3000, false);
  await frame();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
});

test("a new graph arriving while the old rows in view had not arrived keeps the scroll position", async () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  // The far pages never arrive from the old graph.
  commands.graphRows.mockImplementation(() => new Promise(() => {}));
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = FAR * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  await frame();
  serveNew(1000);
  await replaceGraph(1, 1000, false);
  for (let i = 0; i < 3; i++) await frame();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
  expect(spacerHeight()).toBe(`${100_000 * ROW_HEIGHT}px`);
});

test("a new graph still walking whose rows cover the view before its length does keeps the position", async () => {
  const scroller = await scrolledFar();
  // The core has laid out more rows than its last word on the length: the pages come full.
  core = { generation: 1, rowAt: (i) => row(i, "n"), indexOf: () => null };
  await replaceGraph(1, FAR + 10, false);
  for (let i = 0; i < 3; i++) await frame();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
  expect(Number(spacerHeight().slice(0, -2))).toBeGreaterThanOrEqual(FAR * ROW_HEIGHT + VIEWPORT);
});

test("a new graph that completes above the position ends the view at its last rows", async () => {
  const scroller = await scrolledFar();
  serveNew(1000);
  await replaceGraph(1, 1000, false);
  await frame();
  await replaceGraph(1, 1000, true);
  await frame();
  await frame();
  expect(spacerHeight()).toBe(`${1000 * ROW_HEIGHT}px`);
  expect(scroller.scrollTop).toBe(1000 * ROW_HEIGHT - VIEWPORT);
  expect(shown("summary n999")).toBe(true);
  expect(shown(`summary ${FAR}`)).toBe(false);
});

test("a new graph that completes longer keeps the position", async () => {
  const scroller = await scrolledFar();
  serveNew(150_000);
  await replaceGraph(1, 150_000, true);
  await frame();
  await frame();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
  expect(shown(`summary n${FAR}`)).toBe(true);
  expect(spacerHeight()).toBe(`${150_000 * ROW_HEIGHT}px`);
});

test("a pending reveal is cancelled by scrolling by hand, choosing a row, or another selection", async () => {
  for (const cancel of ["wheel", "click", "select"] as const) {
    const onSelect = vi.fn();
    const handle = createRef<GraphHandle>();
    commands.graphLen.mockResolvedValue({ generation: 0, known: 1000, complete: false });
    core.indexOf = () => null;
    const { rerender, unmount } = render(
      <GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />,
    );
    await frame();
    await frame();
    await act(async () => handle.current!.reveal(row(40_000).oid));
    const scroller = screen.getByLabelText("Commit graph");
    if (cancel === "wheel") fireEvent.wheel(scroller);
    if (cancel === "click") fireEvent.click(scroller, { clientY: 3 * ROW_HEIGHT + 2 });
    if (cancel === "select") rerender(<GraphCanvas ref={handle} repoId={3} selectedOid={row(7).oid} onSelect={onSelect} />);
    const before = scroller.scrollTop;
    // The walk reaches the commit after all.
    core.indexOf = plainIndex;
    await replaceGraph(0, 50_000, false);
    await frame();
    expect(scroller.scrollTop, cancel).toBe(before);
    expect(onSelect, cancel).not.toHaveBeenCalledWith(row(40_000).oid);
    unmount();
    core.indexOf = plainIndex;
  }
});

test("Space and Shift+Space cancel a pending reveal, and let the scroller scroll", async () => {
  for (const shiftKey of [false, true]) {
    const onSelect = vi.fn();
    const handle = createRef<GraphHandle>();
    commands.graphLen.mockResolvedValue({ generation: 0, known: 1000, complete: false });
    core.indexOf = () => null;
    const { unmount } = render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
    await frame();
    await act(async () => handle.current!.reveal(row(40_000).oid));
    const scroller = screen.getByLabelText("Commit graph");
    const used = !fireEvent.keyDown(scroller, { key: " ", shiftKey });
    expect(used).toBe(false);
    core.indexOf = plainIndex;
    await replaceGraph(0, 50_000, false);
    await frame();
    expect(onSelect).not.toHaveBeenCalledWith(row(40_000).oid);
    unmount();
  }
});

test("the tail of a wheel gesture begun before a reveal does not cancel it; a new gesture does", async () => {
  let now = 1000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  commands.graphLen.mockResolvedValue({ generation: 0, known: 1000, complete: false });
  core.indexOf = () => null;
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  fireEvent.wheel(scroller);
  now = 1050;
  await act(async () => handle.current!.reveal(row(40_000).oid));
  // The trackpad's inertia goes on after the reveal.
  for (now = 1066; now < 1300; now += 16) fireEvent.wheel(scroller);
  core.indexOf = plainIndex;
  await replaceGraph(0, 50_000, false);
  await frame();
  expect(onSelect).toHaveBeenCalledWith(row(40_000).oid);
  // A gesture begun after the reveal cancels the next one.
  core.indexOf = () => null;
  await act(async () => handle.current!.reveal(row(45_000).oid));
  now = 2000;
  fireEvent.wheel(scroller);
  core.indexOf = plainIndex;
  await replaceGraph(0, 60_000, false);
  await frame();
  expect(onSelect).not.toHaveBeenCalledWith(row(45_000).oid);
});

test("moved to a display with another pixel ratio, the canvas is drawn again at it, with no scroll or resize", async () => {
  const queries: { media: string; listeners: (() => void)[] }[] = [];
  vi.stubGlobal("matchMedia", (media: string) => {
    const q = { media, listeners: [] as (() => void)[] };
    queries.push(q);
    return { media, addEventListener: (_: string, l: () => void) => q.listeners.push(l), removeEventListener: (_: string, l: () => void) => (q.listeners = q.listeners.filter((x) => x !== l)) };
  });
  vi.stubGlobal("devicePixelRatio", 1);
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  const canvas = document.querySelector("canvas")!;
  expect(canvas.width).toBe(800);
  expect(queries.at(-1)!.media).toBe("(resolution: 1dppx)");
  vi.stubGlobal("devicePixelRatio", 2);
  await act(async () => queries.at(-1)!.listeners.forEach((l) => l()));
  await frame();
  expect(canvas.width).toBe(1600);
  // Watched again at the new ratio.
  expect(queries.at(-1)!.media).toBe("(resolution: 2dppx)");
  expect(queries.at(-1)!.listeners).toHaveLength(1);
  expect(queries.at(-2)!.listeners).toHaveLength(0);
});

test("the graph's focusable element has a role and a name", async () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  const graph = screen.getByRole("application", { name: "Commit graph" });
  expect(graph.tabIndex).toBe(0);
  expect(graph.getAttribute("aria-roledescription")).toBe("commit graph");
});

const LIMIT = 1000;
const endLine = `Showing the newest ${LIMIT.toLocaleString()} commits. Change the limit in Settings.`;
const older = `That commit is older than the newest ${LIMIT.toLocaleString()} commits loaded. Raise the limit in Settings to show it.`;

/** The graph holds the newest LIMIT commits of a longer history. */
function serveTruncated() {
  commands.graphLen.mockResolvedValue(len({ known: LIMIT, truncated: true, limit: LIMIT }));
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({
      generation: 0,
      rows: Array.from({ length: Math.max(0, Math.min(end, LIMIT) - start) }, (_, i) => row(start + i)),
    }),
  );
  core.indexOf = (oid) => {
    const i = plainIndex(oid);
    return i !== null && i < LIMIT ? i : null;
  };
  // The walk reached these (references and parents of the last rows) and did not load them.
  core.pastLimit = (oid) => oid === row(5000).oid;
}

test("a graph cut at its limit ends with one line below its last row, reachable from the keyboard", async () => {
  serveTruncated();
  const onSelect = vi.fn();
  const { rerender } = render(<GraphCanvas repoId={3} selectedOid={row(LIMIT - 1).oid} onSelect={onSelect} />);
  await frame();
  await frame();
  const end = screen.getByText(endLine);
  // In the scrolled content, right below the last row; the content is one row taller.
  expect(screen.getByLabelText("Commit graph").contains(end)).toBe(true);
  expect(end.style.top).toBe(`${LIMIT * ROW_HEIGHT}px`);
  expect(spacerHeight()).toBe(`${(LIMIT + 1) * ROW_HEIGHT}px`);
  // Down from the last row reads the line out; the selection stays.
  fireEvent.keyDown(screen.getByLabelText("Commit graph"), { key: "ArrowDown" });
  expect(liveText()).toBe(endLine);
  expect(onSelect).not.toHaveBeenCalled();
  rerender(<GraphCanvas repoId={3} selectedOid={row(LIMIT - 1).oid} onSelect={onSelect} />);
});

test("a graph that holds its whole history has no end line", async () => {
  commands.graphLen.mockResolvedValue({ generation: 0, known: LIMIT, complete: true, truncated: false });
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  expect(screen.queryByText(endLine)).toBeNull();
  expect(spacerHeight()).toBe(`${LIMIT * ROW_HEIGHT}px`);
});

test("the end line follows a new graph: a restart with another limit", async () => {
  serveTruncated();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  expect(screen.getByText(endLine)).toBeTruthy();
  // Walking again: no end line until the new graph is complete.
  await replaceGraph(1, 200, false);
  await frame();
  expect(screen.queryByText(endLine)).toBeNull();
  await replaceGraph(1, 5000, true, true, { limit: 5000 });
  await frame();
  expect(screen.getByText(`Showing the newest ${(5000).toLocaleString()} commits. Change the limit in Settings.`)).toBeTruthy();
});

test("revealing a commit older than the loaded commits says so once the walk is complete", async () => {
  serveTruncated();
  commands.graphLen.mockResolvedValue(len({ known: 500, complete: false, limit: LIMIT }));
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await act(async () => handle.current!.reveal(row(5000).oid));
  // Still walking: it may yet be reached.
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  await replaceGraph(0, LIMIT, true, true, { limit: LIMIT });
  // Information, not an error.
  expect(notice.notifyInfo).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).toHaveBeenCalledWith(older, null, 3);
  expect(notice.notifyError).not.toHaveBeenCalled();
  expect(screen.getByLabelText("Commit graph").scrollTop).toBe(0);
});

test("revealing a stash in a cut graph says nothing: the walk never reaches stashes", async () => {
  serveTruncated();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await act(async () => handle.current!.reveal("c".repeat(40)));
  await frame();
  expect(commands.graphIndexOf).toHaveBeenCalledWith(3, "c".repeat(40));
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  expect(notice.notifyError).not.toHaveBeenCalled();
  expect(screen.getByLabelText("Commit graph").scrollTop).toBe(0);
});

test("a selection no longer in the history is deselected without a notice in a cut graph", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={"a".repeat(40)} onSelect={onSelect} />);
  serveTruncated();
  await frame();
  await frame();
  expect(onSelect).toHaveBeenCalledWith(null);
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  expect(notice.notifyError).not.toHaveBeenCalled();
});

test("a selected commit beyond a smaller limit is deselected with a notice", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(5000).oid} onSelect={onSelect} />);
  await frame();
  serveTruncated();
  core.generation = 1;
  await replaceGraph(1, LIMIT, true, true, { limit: LIMIT });
  expect(onSelect).toHaveBeenCalledWith(null);
  expect(notice.notifyInfo).toHaveBeenCalledWith(older, null, 3);
});

test("a commit the whole walk never reached is not said to be older than the limit", async () => {
  const handle = createRef<GraphHandle>();
  core.indexOf = () => null;
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await act(async () => handle.current!.reveal("f".repeat(40)));
  expect(notice.notifyError).not.toHaveBeenCalled();
  expect(notice.notifyInfo).not.toHaveBeenCalled();
});

// The graph's scope.

const ANA = "ana@example.com";
/** The text in the line the graph shows below its rows, and the row it sits at. */
const endText = () => document.querySelector<HTMLElement>("[data-graph-end]");

test("the scope, limit and e-mail a graph reports reach onInfo", async () => {
  commands.graphLen.mockResolvedValue(len({ scope: "CurrentBranch", limit: 1000, email: ANA }));
  const onInfo = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} onInfo={onInfo} />);
  await frame();
  expect(onInfo).toHaveBeenCalledTimes(1);
  expect(onInfo).toHaveBeenLastCalledWith({ scope: "CurrentBranch", limit: 1000, email: ANA });
  // More of the same graph, and a newer graph built the same way: nothing new.
  await replaceGraph(0, 100_000, true, false, { scope: "CurrentBranch", limit: 1000, email: ANA });
  await replaceGraph(1, 50, false, false, { scope: "CurrentBranch", limit: 1000, email: ANA });
  expect(onInfo).toHaveBeenCalledTimes(1);
  // A newer graph in another scope, with another limit, with another e-mail.
  await replaceGraph(2, 50, false, false, { scope: "Mine", limit: 1000, email: ANA });
  expect(onInfo).toHaveBeenCalledTimes(2);
  expect(onInfo).toHaveBeenLastCalledWith({ scope: "Mine", limit: 1000, email: ANA });
  await replaceGraph(3, 50, false, false, { scope: "Mine", limit: 2000, email: ANA });
  expect(onInfo).toHaveBeenLastCalledWith({ scope: "Mine", limit: 2000, email: ANA });
  await replaceGraph(4, 50, false, false, { scope: "Mine", limit: 2000, email: null });
  expect(onInfo).toHaveBeenCalledTimes(4);
  expect(onInfo).toHaveBeenLastCalledWith({ scope: "Mine", limit: 2000, email: null });
  // News of an older graph changes nothing.
  await replaceGraph(3, 50, false, false, { scope: "All", limit: 2000, email: ANA });
  expect(onInfo).toHaveBeenCalledTimes(4);
});

test("setScope asks the core and follows its answer", async () => {
  commands.graphLen.mockResolvedValue(len({ email: ANA }));
  commands.graphSetScope.mockResolvedValue(len({ generation: 1, known: 0, complete: false, scope: "Mine", email: ANA }));
  const handle = createRef<GraphHandle>();
  const onInfo = vi.fn();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} onInfo={onInfo} />);
  await frame();
  expect(onInfo).toHaveBeenLastCalledWith({ scope: "All", limit: 100_000, email: ANA });
  await act(async () => handle.current!.setScope("Mine"));
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  expect(commands.graphSetScope).toHaveBeenCalledWith(3, "Mine");
  // No progress event was sent: the answer itself is the new graph.
  expect(onInfo).toHaveBeenLastCalledWith({ scope: "Mine", limit: 100_000, email: ANA });
});

test("a failed scope change is reported", async () => {
  const onError = vi.fn();
  commands.graphSetScope.mockRejectedValue({ kind: "Internal", message: "no" });
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} onError={onError} />);
  await frame();
  await act(async () => handle.current!.setScope("CurrentBranch"));
  expect(onError).toHaveBeenCalledWith({ kind: "Internal", message: "no" });
});

test("the end line names the scope and the limit", async () => {
  commands.graphLen.mockResolvedValue(len({ known: 1000, truncated: true, scope: "CurrentBranch", limit: 1000 }));
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  expect(endText()!.textContent).toBe(`Showing the newest ${(1000).toLocaleString()} commits of this branch. Change the limit in Settings.`);
  expect(endText()!.style.top).toBe(`${1000 * ROW_HEIGHT}px`);
  // It starts where messages start: after the graph column, its bar and the padding.
  expect(endText()!.style.left).toBe("calc(var(--mg-refs-col) + var(--mg-graph-col, 56px) + 10px)");
  await replaceGraph(1, 37, true, true, { scope: "Mine", limit: 1000, email: ANA });
  await frame();
  expect(endText()!.textContent).toBe(`Showing your commits among the newest ${(1000).toLocaleString()}. Change the limit in Settings.`);
  // One row below row 36, the last.
  expect(endText()!.style.top).toBe(`${37 * ROW_HEIGHT}px`);
});

test("a complete Mine graph with no rows says so", async () => {
  commands.graphLen.mockResolvedValue(len({ known: 0, truncated: true, scope: "Mine", limit: 1000, email: ANA }));
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  expect(endText()!.textContent).toBe(`None of the newest ${(1000).toLocaleString()} commits are yours. Git knows you as ${ANA}.`);
  expect(endText()!.style.top).toBe("0px");
  // Still walking: nothing is said yet.
  await replaceGraph(1, 0, false, false, { scope: "Mine", limit: 1000, email: ANA });
  expect(endText()).toBeNull();
  await replaceGraph(1, 0, true, false, { scope: "Mine", limit: 1000, email: ANA });
  expect(endText()!.textContent).toBe(`No commits here are yours. Git knows you as ${ANA}.`);
  expect(endText()!.style.top).toBe("0px");
  await replaceGraph(2, 0, true, false, { scope: "Mine", limit: 1000, email: null });
  expect(endText()!.textContent).toBe("Set user.email in Git to see your commits.");
  // Another scope with no rows says nothing of the person's commits.
  await replaceGraph(3, 0, true, false, { scope: "CurrentBranch", limit: 1000, email: ANA });
  expect(endText()).toBeNull();
});

test("the notice for a commit older than the limit names the limit, not the rows", async () => {
  commands.graphLen.mockResolvedValue(len({ known: 37, truncated: true, scope: "Mine", limit: 1000, email: ANA }));
  core.indexOf = () => null;
  core.pastLimit = (oid) => oid === row(5000).oid;
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await act(async () => handle.current!.reveal(row(5000).oid));
  expect(notice.notifyInfo).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).toHaveBeenCalledWith(older, null, 3);
  expect(commands.graphSetScope).not.toHaveBeenCalled();
});

/** Renders the graph with row 400 selected and scrolled to; returns the scroll element. */
async function selectedFar(onSelect: (oid: string | null) => void) {
  render(<GraphCanvas repoId={3} selectedOid={row(400).oid} onSelect={onSelect} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = 400 * ROW_HEIGHT - VIEWPORT / 2;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  return scroller;
}

/**
 * From now on the core's answers for rows wait until `release` is called; they are then
 * the rows of `core` as it is at that time.
 */
function holdRows() {
  const held: (() => void)[] = [];
  commands.graphRows.mockImplementation(
    (_id: number, start: number, end: number) =>
      new Promise((resolve) =>
        held.push(() =>
          resolve({ generation: core.generation, rows: Array.from({ length: Math.max(0, Math.min(end, 100_000) - start) }, (_, i) => core.rowAt(start + i)) }),
        ),
      ),
  );
  return {
    release: async () => {
      await act(async () => held.splice(0).forEach((r) => r()));
      await frame();
    },
  };
}

/** No row of the frame drawn was left blank, and the rows drawn include `summary`. */
function drawnWithoutBlank(scroller: HTMLElement, blankBefore: number, summary: string) {
  expect(Number(scroller.dataset.blankRowsTotal)).toBe(blankBefore);
  expect(shown(summary)).toBe(true);
}

test("after a scope change the graph scrolls to the selected commit when it is kept", async () => {
  const onSelect = vi.fn();
  const scroller = await selectedFar(onSelect);
  const blank = Number(scroller.dataset.blankRowsTotal);
  const before = scroller.scrollTop;
  const rows = holdRows();
  core = { generation: 1, rowAt: (i) => (i === 3 ? row(400) : row(i, "m")), indexOf: (oid) => (oid === row(400).oid ? 3 : null) };
  await replaceGraph(1, 2000, true, false, { scope: "Mine", email: ANA });
  for (let i = 0; i < 3; i++) await frame();
  // The new rows at the commit have not arrived: the old rows stay drawn where they were.
  expect(scroller.scrollTop).toBe(before);
  drawnWithoutBlank(scroller, blank, "summary 400");
  expect(shown("summary m")).toBe(false);
  await rows.release();
  await frame();
  expect(onSelect).not.toHaveBeenCalled();
  expect(3 * ROW_HEIGHT).toBeGreaterThanOrEqual(scroller.scrollTop);
  expect(4 * ROW_HEIGHT).toBeLessThanOrEqual(scroller.scrollTop + VIEWPORT);
  await rows.release();
  drawnWithoutBlank(scroller, blank, "summary m4");
  expect(liveText()).toContain("summary 400");
});

test("after a scope change that drops the selection the graph is at the top", async () => {
  const onSelect = vi.fn();
  const scroller = await selectedFar(onSelect);
  const blank = Number(scroller.dataset.blankRowsTotal);
  const before = scroller.scrollTop;
  const rows = holdRows();
  core = { generation: 1, rowAt: (i) => row(i, "m"), indexOf: () => null };
  await replaceGraph(1, 2000, true, false, { scope: "CurrentBranch" });
  for (let i = 0; i < 3; i++) await frame();
  expect(onSelect).toHaveBeenCalledWith(null);
  expect(scroller.scrollTop).toBe(before);
  drawnWithoutBlank(scroller, blank, "summary 400");
  await rows.release();
  await rows.release();
  expect(scroller.scrollTop).toBe(0);
  drawnWithoutBlank(scroller, blank, "summary m0");
});

test("after a scope change with nothing selected the graph is at the top", async () => {
  const scroller = await scrolledFar();
  const blank = Number(scroller.dataset.blankRowsTotal);
  const rows = holdRows();
  core = { generation: 1, rowAt: (i) => row(i, "n"), indexOf: () => null };
  await replaceGraph(1, 5000, true, false, { scope: "CurrentBranch" });
  for (let i = 0; i < 3; i++) await frame();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
  drawnWithoutBlank(scroller, blank, `summary ${FAR}`);
  expect(shown("summary n")).toBe(false);
  await rows.release();
  await rows.release();
  expect(scroller.scrollTop).toBe(0);
  drawnWithoutBlank(scroller, blank, "summary n0");
  expect(shown(`summary ${FAR}`)).toBe(false);
});

test("scrolling by hand while the new graph's rows are on their way cancels the jump", async () => {
  const scroller = await scrolledFar();
  const rows = holdRows();
  core = { generation: 1, rowAt: (i) => row(i, "n"), indexOf: () => null };
  await replaceGraph(1, 100_000, true, false, { scope: "CurrentBranch" });
  await frame();
  fireEvent.wheel(scroller);
  await rows.release();
  await rows.release();
  expect(scroller.scrollTop).toBe(FAR * ROW_HEIGHT);
});

/** The commit a branch of another line points at: no row in Current branch. */
const OTHER = row(7, "b").oid;

/** A complete Current branch graph that left OTHER out; `all` is what All then serves. */
function serveCurrentBranch(all: { reached: () => boolean; at: number | null; pastLimit?: boolean }) {
  commands.graphLen.mockResolvedValue(len({ known: 50, scope: "CurrentBranch", limit: 1000, email: ANA }));
  core.indexOf = (oid) => (oid === OTHER ? null : plainIndex(oid));
  core.outsideScope = (oid) => oid === OTHER;
  commands.graphSetScope.mockImplementation(() => {
    core = {
      generation: 1,
      rowAt: (i) => (i === all.at ? row(7, "b") : row(i, "a")),
      indexOf: (oid) => (oid === OTHER && all.reached() ? all.at : null),
      pastLimit: (oid) => oid === OTHER && all.reached() && all.pastLimit === true,
    };
    return Promise.resolve(len({ generation: 1, known: 0, complete: false, scope: "All", limit: 1000, email: ANA }));
  });
}

test("revealing a commit the scope left out changes the scope to All and shows it", async () => {
  let reached = false;
  serveCurrentBranch({ reached: () => reached, at: 7 });
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await act(async () => handle.current!.reveal(OTHER));
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  expect(commands.graphSetScope).toHaveBeenCalledWith(3, "All");
  // The All graph is being walked: not found yet, nothing said.
  expect(onSelect).not.toHaveBeenCalled();
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  reached = true;
  await replaceGraph(1, 1000, true, true, { scope: "All", limit: 1000, email: ANA });
  await frame();
  expect(onSelect).toHaveBeenCalledWith(OTHER);
  expect(notice.notifyInfo).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).toHaveBeenCalledWith("Showing all commits to show this one.", null, 3);
  const scroller = screen.getByLabelText("Commit graph");
  expect(7 * ROW_HEIGHT).toBeGreaterThanOrEqual(scroller.scrollTop);
  expect(8 * ROW_HEIGHT).toBeLessThanOrEqual(scroller.scrollTop + VIEWPORT);
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
});

test("a commit the scope left out that All cannot show either", async () => {
  let reached = false;
  serveCurrentBranch({ reached: () => reached, at: null, pastLimit: true });
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await act(async () => handle.current!.reveal(OTHER));
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  reached = true;
  await replaceGraph(1, 1000, true, true, { scope: "All", limit: 1000, email: ANA });
  await frame();
  expect(notice.notifyInfo).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).toHaveBeenCalledWith(older, null, 3);
  expect(onSelect).not.toHaveBeenCalled();
  // Later news (a fetch, a new commit) asks for no scope change.
  core.generation = 2;
  await replaceGraph(2, 500, false, false, { scope: "All", limit: 1000, email: ANA });
  await replaceGraph(2, 1000, true, true, { scope: "All", limit: 1000, email: ANA });
  await frame();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).toHaveBeenCalledTimes(1);
});

test("a scope change answered with the graph before waits for the next graph, asking once", async () => {
  serveCurrentBranch({ reached: () => true, at: 7 });
  const toAll = commands.graphSetScope.getMockImplementation()!;
  // A fetch replaced the graph in the same moment: the answer is the graph in place before.
  commands.graphSetScope.mockImplementation(() => Promise.resolve(len({ known: 50, scope: "CurrentBranch", limit: 1000, email: ANA })));
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await act(async () => handle.current!.reveal(OTHER));
  await frame();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  expect(onSelect).not.toHaveBeenCalled();
  // The All graph the core builds next.
  void toAll();
  await replaceGraph(1, 1000, true, true, { scope: "All", limit: 1000, email: ANA });
  await frame();
  expect(onSelect).toHaveBeenCalledWith(OTHER);
  expect(notice.notifyInfo).toHaveBeenCalledWith("Showing all commits to show this one.", null, 3);
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
});

test("a selected commit the scope leaves out is deselected without changing the scope", async () => {
  serveCurrentBranch({ reached: () => true, at: 7 });
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={OTHER} onSelect={onSelect} />);
  await frame();
  await frame();
  expect(onSelect).toHaveBeenCalledWith(null);
  expect(commands.graphSetScope).not.toHaveBeenCalled();
  expect(notice.notifyInfo).not.toHaveBeenCalled();
});

test("a stash or unknown commit changes nothing", async () => {
  serveCurrentBranch({ reached: () => true, at: 7 });
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await act(async () => handle.current!.reveal("c".repeat(40)));
  await frame();
  expect(commands.graphIndexOf).toHaveBeenCalledWith(3, "c".repeat(40));
  expect(commands.graphSetScope).not.toHaveBeenCalled();
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  expect(onSelect).not.toHaveBeenCalled();
});

test("a reveal whose scope change is refused ends there, the selection kept", async () => {
  serveCurrentBranch({ reached: () => true, at: 7 });
  commands.graphSetScope.mockRejectedValue({ kind: "Internal", message: "no" });
  const onSelect = vi.fn();
  const onError = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={row(3).oid} onSelect={onSelect} onError={onError} />);
  await frame();
  await act(async () => handle.current!.reveal(OTHER));
  await frame();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  // Reported once, by the error path; no notice besides.
  expect(onError).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  // The reveal is over: a later graph that holds the commit does not show it.
  core = { generation: 1, rowAt: (i) => (i === 7 ? row(7, "b") : row(i, "a")), indexOf: (oid) => (oid === OTHER ? 7 : oid === row(3).oid ? 3 : null) };
  await replaceGraph(1, 1000, true, false, { scope: "All", limit: 1000, email: ANA });
  await frame();
  expect(onSelect).not.toHaveBeenCalled();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
});

test("a reveal whose next graph is complete and still leaves the commit out ends there", async () => {
  serveCurrentBranch({ reached: () => true, at: 7 });
  // The graph in place answers (a race); the graph after it is again Current branch.
  commands.graphSetScope.mockResolvedValue(len({ known: 50, scope: "CurrentBranch", limit: 1000, email: ANA }));
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={row(3).oid} onSelect={onSelect} />);
  await frame();
  await act(async () => handle.current!.reveal(OTHER));
  await frame();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  core.generation = 1;
  await replaceGraph(1, 50, true, false, { scope: "CurrentBranch", limit: 1000, email: ANA });
  await frame();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  // Ended: an All graph that comes later does not show it, and the selection stays.
  core = { generation: 2, rowAt: (i) => (i === 7 ? row(7, "b") : row(i, "a")), indexOf: (oid) => (oid === OTHER ? 7 : oid === row(3).oid ? 3 : null) };
  await replaceGraph(2, 1000, true, false, { scope: "All", limit: 1000, email: ANA });
  await frame();
  expect(onSelect).not.toHaveBeenCalled();
  expect(commands.graphSetScope).toHaveBeenCalledTimes(1);
});

/**
 * From now on the core's answers to `graph_index_of` wait until `release` is called; they
 * are then answered from `core` as it is at that time.
 */
function holdIndexOf() {
  const held: (() => void)[] = [];
  commands.graphIndexOf.mockImplementation(
    (_id: number, oid: string) =>
      new Promise((resolve) =>
        held.push(() => resolve({ generation: core.generation, index: core.indexOf(oid), past_limit: false, outside_scope: false })),
      ),
  );
  return {
    release: async () => {
      await act(async () => held.splice(0).forEach((r) => r()));
      await frame();
    },
  };
}

const NONE_MINE = `No commits here are yours. Git knows you as ${ANA}.`;

test("a late answer never un-completes a graph with no rows: the Mine sentence stays, the old rows go", async () => {
  commands.graphLen.mockResolvedValue(len({ email: ANA }));
  let answer!: (l: GraphLength_Serialize) => void;
  commands.graphSetScope.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  for (let i = 0; i < 3; i++) await frame();
  expect(shown("summary 3")).toBe(true);
  serveNew(0);
  await act(async () => handle.current!.setScope("Mine"));
  // The walk ends before the command's answer, computed earlier, arrives.
  await replaceGraph(1, 0, true, false, { scope: "Mine", limit: 1000, email: ANA });
  await act(async () => answer(len({ generation: 1, known: 0, complete: false, scope: "Mine", limit: 1000, email: ANA })));
  for (let i = 0; i < 3; i++) await frame();
  expect(endText()!.textContent).toBe(NONE_MINE);
  expect(shown("summary")).toBe(false);
});

test("late news of a graph never un-completes it: the end line stays", async () => {
  serveTruncated();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  expect(screen.getByText(endLine)).toBeTruthy();
  // News of the same graph from while its walk ran, arriving after the walk completed.
  await replaceGraph(0, LIMIT, false, false, { limit: LIMIT });
  await frame();
  expect(screen.getByText(endLine)).toBeTruthy();
  expect(spacerHeight()).toBe(`${(LIMIT + 1) * ROW_HEIGHT}px`);
});

test("the Mine sentences of a graph with no rows are announced when they appear", async () => {
  commands.graphLen.mockResolvedValue(len({ known: 0, truncated: true, scope: "Mine", limit: 1000, email: ANA }));
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  expect(liveText()).toBe(`None of the newest ${(1000).toLocaleString()} commits are yours. Git knows you as ${ANA}.`);
  await replaceGraph(1, 0, true, false, { scope: "Mine", limit: 1000, email: ANA });
  expect(liveText()).toBe(NONE_MINE);
  await replaceGraph(2, 0, true, false, { scope: "Mine", limit: 1000, email: null });
  expect(liveText()).toBe("Set user.email in Git to see your commits.");
  // All, then Mine again: said again.
  await replaceGraph(3, 100_000, true, false, { scope: "All", limit: 1000, email: ANA });
  expect(liveText()).toBe("");
  await replaceGraph(4, 0, false, false, { scope: "Mine", limit: 1000, email: ANA });
  expect(liveText()).toBe("");
  await replaceGraph(4, 0, true, false, { scope: "Mine", limit: 1000, email: ANA });
  expect(liveText()).toBe(NONE_MINE);
});

test("with a commit selected, choosing Mine where none are yours: the sentence stays in the live region once the selection is dropped", async () => {
  commands.graphLen.mockResolvedValue(len({ email: ANA }));
  const handle = createRef<GraphHandle>();
  function Owner() {
    const [selected, setSelected] = useState<string | null>(row(2).oid);
    return <GraphCanvas ref={handle} repoId={3} selectedOid={selected} onSelect={setSelected} />;
  }
  render(<Owner />);
  for (let i = 0; i < 3; i++) await frame();
  expect(liveText()).toContain("summary 2");
  core = { generation: 1, rowAt: (i) => row(i), indexOf: () => null };
  commands.graphSetScope.mockResolvedValue(len({ generation: 1, known: 0, complete: true, scope: "Mine", limit: 100_000, email: ANA }));
  await act(async () => handle.current!.setScope("Mine"));
  for (let i = 0; i < 3; i++) await frame();
  expect(liveText()).toBe(NONE_MINE);
});

test("a widened reveal whose row is in view at the old position stays there, not at the top", async () => {
  serveCurrentBranch({ reached: () => true, at: 30 });
  const onSelect = vi.fn();
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = 25 * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  await act(async () => handle.current!.reveal(OTHER));
  await replaceGraph(1, 1000, true, true, { scope: "All", limit: 1000, email: ANA });
  for (let i = 0; i < 3; i++) await frame();
  expect(onSelect).toHaveBeenCalledWith(OTHER);
  expect(notice.notifyInfo).toHaveBeenCalledWith("Showing all commits to show this one.", null, 3);
  expect(30 * ROW_HEIGHT).toBeGreaterThanOrEqual(scroller.scrollTop);
  expect(31 * ROW_HEIGHT).toBeLessThanOrEqual(scroller.scrollTop + VIEWPORT);
});

test("two scope changes before any rows arrive land where the second one says", async () => {
  const onSelect = vi.fn();
  const scroller = await selectedFar(onSelect);
  const before = scroller.scrollTop;
  const rows = holdRows();
  // First: the selected commit is at row 3000 of the new graph; its rows are on their way.
  core = { generation: 1, rowAt: (i) => (i === 3000 ? row(400) : row(i, "m")), indexOf: (oid) => (oid === row(400).oid ? 3000 : null) };
  await replaceGraph(1, 5000, true, false, { scope: "Mine", email: ANA });
  await frame();
  await frame();
  // Second, before any row arrived: the commit is at row 10, and its locate waits.
  const located = holdIndexOf();
  core = { generation: 2, rowAt: (i) => (i === 10 ? row(400) : row(i, "c")), indexOf: (oid) => (oid === row(400).oid ? 10 : null) };
  await replaceGraph(2, 5000, true, false, { scope: "CurrentBranch", email: ANA });
  await rows.release();
  await rows.release();
  // Not where the first change was going.
  expect(scroller.scrollTop).toBe(before);
  await located.release();
  await rows.release();
  await rows.release();
  expect(10 * ROW_HEIGHT).toBeGreaterThanOrEqual(scroller.scrollTop);
  expect(11 * ROW_HEIGHT).toBeLessThanOrEqual(scroller.scrollTop + VIEWPORT);
  expect(onSelect).not.toHaveBeenCalled();
});

test("a jump to the kept selection still waiting for its rows when a graph in the same scope replaces that one lands where the selection is in the new graph", async () => {
  const onSelect = vi.fn();
  const scroller = await selectedFar(onSelect);
  const rows = holdRows();
  core = { generation: 1, rowAt: (i) => (i === 3000 ? row(400) : row(i, "m")), indexOf: (oid) => (oid === row(400).oid ? 3000 : null) };
  await replaceGraph(1, 5000, true, false, { scope: "Mine", email: ANA });
  await frame();
  await frame();
  // The same scope again before the jump's rows arrived: the commit is at row 10 now.
  core = { generation: 2, rowAt: (i) => (i === 10 ? row(400) : row(i, "c")), indexOf: (oid) => (oid === row(400).oid ? 10 : null) };
  await replaceGraph(2, 5000, true, false, { scope: "Mine", email: ANA });
  for (let i = 0; i < 4; i++) await rows.release();
  expect(10 * ROW_HEIGHT).toBeGreaterThanOrEqual(scroller.scrollTop);
  expect(11 * ROW_HEIGHT).toBeLessThanOrEqual(scroller.scrollTop + VIEWPORT);
  expect(onSelect).not.toHaveBeenCalled();
});

test("a kept selection keeps the old rows in place while a shorter graph locates it", async () => {
  const onSelect = vi.fn();
  const scroller = await selectedFar(onSelect);
  const blank = Number(scroller.dataset.blankRowsTotal);
  const before = scroller.scrollTop;
  const located = holdIndexOf();
  core = { generation: 1, rowAt: (i) => (i === 3 ? row(400) : row(i, "m")), indexOf: (oid) => (oid === row(400).oid ? 3 : null) };
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({ generation: 1, rows: Array.from({ length: Math.max(0, Math.min(end, 100) - start) }, (_, i) => core.rowAt(start + i)) }),
  );
  // The new graph is complete and ends far above the position before the locate answers.
  await replaceGraph(1, 100, true, false, { scope: "Mine", email: ANA });
  for (let i = 0; i < 3; i++) await frame();
  expect(scroller.scrollTop).toBe(before);
  drawnWithoutBlank(scroller, blank, "summary 400");
  expect(shown("summary m")).toBe(false);
  await located.release();
  await frame();
  await frame();
  expect(3 * ROW_HEIGHT).toBeGreaterThanOrEqual(scroller.scrollTop);
  expect(4 * ROW_HEIGHT).toBeLessThanOrEqual(scroller.scrollTop + VIEWPORT);
  drawnWithoutBlank(scroller, blank, "summary m4");
  expect(onSelect).not.toHaveBeenCalled();
});

test("while a kept selection waits for its row after a scope change, Down moves over the rows drawn", async () => {
  const onSelect = vi.fn();
  const scroller = await selectedFar(onSelect);
  holdIndexOf();
  // The new graph's rows at the position have not arrived: the old rows stay drawn there.
  serveNew(100);
  await replaceGraph(1, 100, false, false, { scope: "Mine", email: ANA });
  for (let i = 0; i < 3; i++) await frame();
  expect(shown("summary 401")).toBe(true);
  fireEvent.keyDown(scroller, { key: "ArrowDown" });
  expect(onSelect).toHaveBeenCalledWith(row(401).oid);
});

test("while a kept selection waits for its row after a scope change, a scroll to where no rows are drawn asks for the new graph's rows there", async () => {
  const scroller = await selectedFar(() => {});
  holdIndexOf();
  // Other commits: the selected one is not among the new graph's rows loaded.
  core = { generation: 1, rowAt: (i) => row(i + 200_000), indexOf: () => null };
  await replaceGraph(1, 100_000, false, false, { scope: "Mine", email: ANA });
  for (let i = 0; i < 3; i++) await frame();
  commands.graphRows.mockClear();
  scroller.scrollTop = FAR * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  for (let i = 0; i < 3; i++) await frame();
  expect(ranges()).toContainEqual([FAR - (FAR % PAGE_SIZE), FAR - (FAR % PAGE_SIZE) + PAGE_SIZE]);
  expect(shown(`summary ${FAR + 200_000}`)).toBe(true);
});

test("a failed locate after a scope change stops the wait: a shorter new graph is drawn at its end", async () => {
  const onSelect = vi.fn();
  const onError = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(400).oid} onSelect={onSelect} onError={onError} />);
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = 400 * ROW_HEIGHT - VIEWPORT / 2;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  commands.graphIndexOf.mockRejectedValue({ kind: "Internal", message: "no" });
  serveNew(100);
  await replaceGraph(1, 100, true, false, { scope: "Mine", email: ANA });
  for (let i = 0; i < 3; i++) await frame();
  expect(onError).toHaveBeenCalledWith({ kind: "Internal", message: "no" });
  expect(scroller.scrollTop).toBe(100 * ROW_HEIGHT - VIEWPORT);
  expect(shown("summary n99")).toBe(true);
});


test("the graph shows a focus ring on keyboard focus: outline-none's style is set back", () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  const classes = screen.getByRole("application", { name: "Commit graph" }).className.split(/\s+/);
  expect(classes).toContain("focus-visible:outline-2");
  expect(classes).toContain("focus-visible:outline-solid");
});

test("Up on the first row leaves the graph for the row above it, selecting nothing", async () => {
  const onSelect = vi.fn();
  const onLeaveTop = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(0).oid} onSelect={onSelect} onLeaveTop={onLeaveTop} />);
  await frame();
  await frame();
  await frame();
  fireEvent.keyDown(screen.getByLabelText("Commit graph"), { key: "ArrowUp" });
  expect(onLeaveTop).toHaveBeenCalledTimes(1);
  expect(onSelect).not.toHaveBeenCalled();
});

test("with no commit selected, Up leaves the graph and Down still selects the first row in view", async () => {
  const onSelect = vi.fn();
  const onLeaveTop = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onLeaveTop={onLeaveTop} />);
  await frame();
  await frame();
  const graph = screen.getByLabelText("Commit graph");
  fireEvent.keyDown(graph, { key: "ArrowUp" });
  expect(onLeaveTop).toHaveBeenCalledTimes(1);
  expect(onSelect).not.toHaveBeenCalled();
  fireEvent.keyDown(graph, { key: "ArrowDown" });
  expect(onSelect).toHaveBeenCalledWith(row(0).oid);
  expect(onLeaveTop).toHaveBeenCalledTimes(1);
});

test("without onLeaveTop, Up with no commit selected selects the first row in view, as before", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} />);
  await frame();
  await frame();
  fireEvent.keyDown(screen.getByLabelText("Commit graph"), { key: "ArrowUp" });
  expect(onSelect).toHaveBeenCalledWith(row(0).oid);
});

/**
 * Every call on the 2D context in the last frame, with the line dash, the fill and stroke
 * styles and the alpha in force at the time.
 */
type Call = { name: string; args: unknown[]; dash: number[]; fill: unknown; stroke: unknown; alpha: number };
let calls: Call[] = [];
function recordCalls() {
  let dash: number[] = [];
  const state: Record<string, unknown> = { globalAlpha: 1 };
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        return (...args: unknown[]) => {
          if (name === "clearRect") {
            calls = [];
            texts = [];
          }
          if (name === "fillText") texts.push(args[0] as string);
          if (name === "setLineDash") dash = args[0] as number[];
          calls.push({ name: String(name), args, dash, fill: state.fillStyle, stroke: state.strokeStyle, alpha: state.globalAlpha as number });
        };
      },
      set: (_t, name, value) => {
        state[String(name)] = value;
        return true;
      },
    },
  );
  vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
}
const dashed = (c: Call) => c.dash.length === 2 && c.dash[0] === 4 && c.dash[1] === 3;
const count = (name: string) => calls.filter((c) => c.name === name).length;

/** Shows a ghost of repository 3 whose forecast is `forecast`, and draws the frames that follow. */
async function ghost(forecast: Forecast) {
  commands.forecast.mockResolvedValue(forecast);
  showGhost(3, { kind: "Reset", rev: "x".repeat(40), name: "xxxxxxx", branch: "main" });
  await frame();
  await frame();
}

test("a ghost label on a row in view is drawn dashed, before that row's own labels", async () => {
  recordCalls();
  core.rowAt = (i) => (i === 2 ? { ...row(2), refs: [{ name: "feat", kind: "Local" }] } : row(i));
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  await ghost({ Moves: { to: row(2).oid, leaves: 1, joins: 0 } });
  expect(calls.some((c) => c.name === "setLineDash" && dashed(c))).toBe(true);
  const ghostText = texts.indexOf("main");
  expect(ghostText).toBeGreaterThanOrEqual(0);
  expect(ghostText).toBeLessThan(texts.indexOf("feat"));
  // The pill is stroked dashed; the dash is put back afterwards.
  expect(calls.some((c) => c.name === "stroke" && dashed(c))).toBe(true);
  expect(calls.at(-1)?.dash).toEqual([]);
  showGhost(3, null);
});

test("ghost parents in view get a dashed ring and a dashed line from the top of lane 0", async () => {
  recordCalls();
  // Lane 0 is 15 px into the graph column, which starts where the branch column ends: the
  // line starts under the working row's ring.
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={120} />);
  await frame();
  await frame();
  await ghost({ Adds: { parents: [row(1).oid, row(3).oid], joins: 1 } });
  expect(calls.some((c) => c.name === "moveTo" && c.args[0] === 135 && c.args[1] === 0 && dashed(c))).toBe(true);
  for (const i of [1, 3]) {
    const cy = i * ROW_HEIGHT + ROW_HEIGHT / 2;
    expect(calls.some((c) => c.name === "arc" && c.args[0] === 135 && c.args[1] === cy && c.args[2] === 7.5 && dashed(c))).toBe(true);
  }
  expect(calls.some((c) => c.name === "stroke" && dashed(c))).toBe(true);
  expect(calls.at(-1)?.dash).toEqual([]);
  showGhost(3, null);
});

test("ghost marks naming only commits out of view draw nothing dashed", async () => {
  recordCalls();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  await ghost({ Adds: { parents: [row(50_000).oid], joins: 1 } });
  expect(calls.some((c) => c.name === "setLineDash" && (c.args[0] as number[]).length > 0)).toBe(false);
  await ghost({ Moves: { to: row(50_000).oid, leaves: 0, joins: 2 } });
  expect(calls.some((c) => c.name === "setLineDash" && (c.args[0] as number[]).length > 0)).toBe(false);
  showGhost(3, null);
});

test("with no ghost nothing is dashed, and a frame draws as much as one whose marks are all out of view", async () => {
  recordCalls();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(calls.some((c) => c.name === "setLineDash" && (c.args[0] as number[]).length > 0)).toBe(false);
  const plain = { fillText: count("fillText"), stroke: count("stroke") };
  expect(plain.fillText).toBeGreaterThan(0);
  await ghost({ Moves: { to: row(50_000).oid, leaves: 0, joins: 2 } });
  expect({ fillText: count("fillText"), stroke: count("stroke") }).toEqual(plain);
  await ghost({ Adds: { parents: [row(50_000).oid], joins: 1 } });
  expect({ fillText: count("fillText"), stroke: count("stroke") }).toEqual(plain);
  // Cleared, the frame is the plain one again.
  showGhost(3, null);
  await frame();
  expect({ fillText: count("fillText"), stroke: count("stroke") }).toEqual(plain);
  expect(calls.some((c) => c.name === "setLineDash")).toBe(false);
});

// ---- Labels under a point, and drags from the graph.

/** The pills drawn in the last frame on row `index`: their x and width, in drawing order. */
function pillsOn(index: number): { x: number; w: number }[] {
  const top = index * ROW_HEIGHT + ROW_HEIGHT / 2 - 9;
  return calls.filter((c) => c.name === "roundRect" && c.args[1] === top).map((c) => ({ x: c.args[0] as number, w: c.args[2] as number }));
}

test("labelAt finds the pill under a point where drawGraph drew it, and nothing beside the pills", async () => {
  recordCalls();
  const labels: RefLabel[] = [
    { name: "main", kind: "Local" },
    { name: "origin/main", kind: "Remote" },
  ];
  core.rowAt = (i) => (i === 2 ? { ...row(2), refs: labels } : row(i));
  // 200 px: room for `main` with its local mark and `origin/main` with its server's icon.
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={200} />);
  await frame();
  await frame();
  await frame();
  const pills = pillsOn(2);
  expect(pills).toHaveLength(2);
  const text = new TextFitter();
  const r = { ...row(2), refs: labels };
  // The branch column 200 px wide; no current branch.
  const at = (x: number) => labelAt(r, x, 200, null, null, text);
  expect(at(pills[1].x + 2)).toEqual(labels[1]);
  expect(at(pills[0].x + 2)).toEqual(labels[0]);
  expect(at(pills[0].x - 1)).toBeNull();
  expect(at(pills[1].x + pills[1].w + 1)).toBeNull();
});

test("a ghost's pill in the narrowest branch column is drawn cut to the column; the summary is drawn", () => {
  recordCalls();
  const ctx = HTMLCanvasElement.prototype.getContext.call(document.createElement("canvas"), "2d") as CanvasRenderingContext2D;
  drawGraph({
    ctx,
    width: 500,
    height: ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: 1,
    row: () => row(0),
    selectedOid: null,
    run: null,
    theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: [""], font: "12px x" },
    lanes: 1,
    now: 0,
    text: new TextFitter(),
    ghost: { label: { oid: row(0).oid, text: "a-very-long-branch-name" }, parents: [] },
    refsWidth: 80,
    current: null,
    target: null,
  });
  // The first pill is always placed, cut to the column's room (80 - 8 on the right).
  expect(count("roundRect")).toBe(1);
  const [pill] = pillsOn(0);
  expect(pill.x).toBe(8);
  expect(pill.x + pill.w).toBeLessThanOrEqual(72);
  expect(texts[0].endsWith("…")).toBe(true);
  expect(texts).toContain("summary 0");
});

// ---- The graph in columns: the branch column, the graph column, the message column.

const THEME = { bg: "bg", fg: "fg", muted: "muted", accent: "accent", selection: "sel", lanes: ["c0", "c1", "c2"], font: "13px x" };
const cyOf = (i: number) => i * ROW_HEIGHT + ROW_HEIGHT / 2;
const withRefs = (refs: RefLabel[], i = 0): GraphRow => ({ ...row(i), refs });
const local = (name: string): RefLabel => ({ name, kind: "Local" });
const tickOf = (name: string) => ({ name, text: `✓ ${name}` });

/** Draws `rows` straight with `drawGraph` (800 px wide, three lanes, the branch column 160 px unless told otherwise). */
function drawRows(rows: GraphRow[], over: Partial<DrawInput> = {}) {
  recordCalls();
  const ctx = HTMLCanvasElement.prototype.getContext.call(document.createElement("canvas"), "2d") as CanvasRenderingContext2D;
  return drawGraph({
    ctx,
    width: 800,
    height: rows.length * ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: rows.length,
    row: (i) => rows[i],
    selectedOid: null,
    run: null,
    theme: THEME,
    lanes: 3,
    now: 0,
    text: new TextFitter(),
    ghost: null,
    refsWidth: 160,
    current: null,
    target: null,
    ...over,
  });
}
test("a selected row has a 2 px accent bar at its left edge, behind nothing; other rows none", () => {
  drawRows([row(0), row(1), row(2)], { selectedOid: row(1).oid });
  const bars = calls.filter((c) => c.name === "fillRect" && c.fill === "accent");
  expect(bars.map((c) => c.args)).toEqual([[0, ROW_HEIGHT, 2, ROW_HEIGHT]]);
});

/** The calls of the last frame from the first `name` call matching `match` on. */
const after = (name: string, match: (c: Call) => boolean) => calls.slice(calls.findIndex((c) => c.name === name && match(c)));
const filledTexts = () => calls.filter((c) => c.name === "fillText").map((c) => c.args[0] as string);
/** The texts drawn on row `index` in the last frame, in drawing order. */
const textsOn = (index: number) => calls.filter((c) => c.name === "fillText" && c.args[2] === cyOf(index)).map((c) => c.args[0] as string);

/** Cases of label layout: refs, column width, current branch, and the labels drawn as pills in order. */
const layoutCases: { what: string; refs: RefLabel[]; refsWidth: number; current: string | null; pills: RefLabel[]; count: string | null }[] = [
  { what: "one label", refs: [local("main")], refsWidth: 160, current: null, pills: [local("main")], count: null },
  {
    what: "the current branch",
    refs: [{ name: "HEAD", kind: "Head" }, local("feature"), local("main")],
    refsWidth: 160,
    current: "main",
    pills: [local("main"), local("feature")],
    count: null,
  },
  {
    what: "HEAD detached",
    refs: [{ name: "HEAD", kind: "Head" }, local("feature"), local("main")],
    refsWidth: 200,
    current: null,
    pills: [{ name: "HEAD", kind: "Head" }, local("feature"), local("main")],
    count: null,
  },
  {
    what: "a narrow column",
    refs: [local("main"), local("feature-long-name"), { name: "v1", kind: "Tag" }],
    refsWidth: 120,
    current: null,
    pills: [local("main")],
    count: "+2",
  },
  {
    what: "a wide column",
    refs: [local("main"), local("feature-long-name"), { name: "v1", kind: "Tag" }],
    refsWidth: 360,
    current: null,
    pills: [local("main"), local("feature-long-name"), { name: "v1", kind: "Tag" }],
    count: null,
  },
  { what: "the narrowest column", refs: [local("a-very-long-branch-name")], refsWidth: 80, current: null, pills: [local("a-very-long-branch-name")], count: null },
  {
    what: "the narrowest column with more",
    refs: [local("a-very-long-branch-name"), local("b"), local("c")],
    refsWidth: 80,
    current: null,
    pills: [local("a-very-long-branch-name")],
    count: "+2",
  },
];

test("labels are laid out in the branch column", () => {
  drawRows([withRefs([local("main")])]);
  const pills = pillsOn(0);
  expect(pills).toHaveLength(1);
  expect(pills[0].x).toBe(8);
  expect(pills[0].x + pills[0].w).toBeLessThanOrEqual(152);
  // After the pill's padding, the local mark and its gap.
  expect(calls.some((c) => c.name === "fillText" && c.args[0] === "main" && c.args[1] === 12 + 14 && c.args[2] === cyOf(0))).toBe(true);
});

test("the current branch's pill is first, ticked, and replaces HEAD", () => {
  const refs: RefLabel[] = [{ name: "HEAD", kind: "Head" }, local("feature"), local("main")];
  drawRows([withRefs(refs)], { current: tickOf("main") });
  expect(filledTexts().slice(0, 2)).toEqual(["✓ main", "feature"]);
  expect(filledTexts()).not.toContain("HEAD");
  expect(filledTexts()).not.toContain("main");
  // Drawn with the accent fill, as HEAD's pill is.
  expect(after("roundRect", () => true).find((c) => c.name === "fill")?.fill).toBe("accent");
  // A remote branch of the same name is not the current branch's pill.
  drawRows([withRefs([{ name: "HEAD", kind: "Head" }, { name: "main", kind: "Remote" }])], { current: tickOf("main") });
  expect(filledTexts().slice(0, 2)).toEqual(["HEAD", "main"]);
  // HEAD detached: drawn as before (200 px: room for both local pills, each with its local mark).
  drawRows([withRefs(refs)], { current: null, refsWidth: 200 });
  expect(filledTexts().slice(0, 3)).toEqual(["HEAD", "feature", "main"]);
  expect(after("roundRect", () => true).find((c) => c.name === "fill")?.fill).toBe("accent");
});

test("what does not fit is counted", () => {
  const refs: RefLabel[] = [local("main"), local("feature-long-name"), { name: "v1", kind: "Tag" }];
  drawRows([withRefs(refs)], { refsWidth: 120 });
  expect(pillsOn(0)).toHaveLength(1);
  const plus = calls.find((c) => c.name === "fillText" && c.args[0] === "+2");
  expect(plus).toBeTruthy();
  // Plain muted text after the pill, on the row's line, inside the column.
  expect(plus!.fill).toBe("muted");
  expect(plus!.args[1]).toBe(pillsOn(0)[0].x + pillsOn(0)[0].w + 4);
  expect(plus!.args[2]).toBe(cyOf(0));
  expect((plus!.args[1] as number) + 14).toBeLessThanOrEqual(112);
  drawRows([withRefs(refs)], { refsWidth: 360 });
  expect(pillsOn(0)).toHaveLength(3);
  expect(filledTexts().some((t) => t.startsWith("+"))).toBe(false);
});

test("the count says +99 at most", () => {
  const refs = Array.from({ length: 150 }, (_, i) => local(`b${i}`));
  drawRows([withRefs(refs)], { refsWidth: 80 });
  expect(filledTexts()).toContain("+99");
});

test("the first pill is cut to the column", () => {
  drawRows([withRefs([local("a-very-long-branch-name")])], { refsWidth: 80 });
  const pills = pillsOn(0);
  expect(pills).toHaveLength(1);
  expect(pills[0].x + pills[0].w).toBeLessThanOrEqual(72);
  expect(filledTexts()[0].endsWith("…")).toBe(true);
});

test("labelAt agrees with the drawing", () => {
  for (const c of layoutCases) {
    const r = withRefs(c.refs);
    drawRows([r], { refsWidth: c.refsWidth, current: c.current === null ? null : tickOf(c.current) });
    const pills = pillsOn(0);
    expect(pills, c.what).toHaveLength(c.pills.length);
    const text = new TextFitter();
    const at = (x: number) => labelAt(r, x, c.refsWidth, c.current === null ? null : tickOf(c.current), null, text);
    pills.forEach((p, k) => {
      for (const x of [p.x, p.x + p.w / 2, p.x + p.w - 1]) expect(at(x), `${c.what}: pill ${k} at ${x}`).toEqual(c.pills[k]);
      expect(at(p.x + p.w + 1), `${c.what}: right of pill ${k}`).toBeNull();
      expect(p.x + p.w, `${c.what}: pill ${k} inside the column`).toBeLessThanOrEqual(c.refsWidth - 8);
    });
    const plus = calls.find((call) => call.name === "fillText" && (call.args[0] as string).startsWith("+"));
    expect(plus?.args[0] ?? null, c.what).toBe(c.count);
    if (plus) {
      const x = plus.args[1] as number;
      for (const p of pills) expect(x, `${c.what}: the count after the pills`).toBeGreaterThanOrEqual(p.x + p.w);
      for (const dx of [0, 5, 13]) expect(at(x + dx), `${c.what}: on the count`).toBeNull();
    }
    for (const x of [c.refsWidth, c.refsWidth + 1, c.refsWidth + 40, 700]) expect(at(x), `${c.what}: at ${x}`).toBeNull();
  }
});

test("a ghost's pill comes first, and labelAt lays out what is drawn: the ghost's own pill answers null", () => {
  const refs: RefLabel[] = [{ name: "HEAD", kind: "Head" }, local("main"), local("feature"), { name: "v1", kind: "Tag" }, { name: "origin/main", kind: "Remote" }];
  const r = withRefs(refs);
  for (const refsWidth of [80, 160, 360]) {
    drawRows([r], { refsWidth, current: tickOf("main"), ghost: { label: { oid: r.oid, text: "ghost-x" }, parents: [] } });
    const pills = pillsOn(0);
    const shown = filledTexts().slice(0, pills.length);
    expect(shown[0], `${refsWidth}`).toBe("ghost-x".slice(0, shown[0].length - 1) + shown[0].slice(-1));
    const text = new TextFitter();
    const at = (x: number) => labelAt(r, x, refsWidth, tickOf("main"), "ghost-x", text);
    // On the ghost's pill: nothing (the commit).
    for (const x of [pills[0].x, pills[0].x + pills[0].w / 2, pills[0].x + pills[0].w - 1]) expect(at(x), `${refsWidth}: ghost at ${x}`).toBeNull();
    // Every other pill drawn answers its own label.
    const expected: Record<string, RefLabel> = { "✓ main": local("main"), feature: local("feature"), v1: refs[3], "origin/main": refs[4] };
    pills.slice(1).forEach((p, k) => {
      const label = expected[shown[k + 1]];
      expect(label, `${refsWidth}: ${shown[k + 1]}`).toBeTruthy();
      for (const x of [p.x, p.x + p.w / 2, p.x + p.w - 1]) expect(at(x), `${refsWidth}: ${shown[k + 1]} at ${x}`).toEqual(label);
    });
  }
  // At 160 the second pill drawn is the ticked one: labelAt answers main there, not feature.
  drawRows([r], { current: tickOf("main"), ghost: { label: { oid: r.oid, text: "ghost-x" }, parents: [] } });
  const second = pillsOn(0)[1];
  expect(labelAt(r, second.x + 2, 160, tickOf("main"), "ghost-x", new TextFitter())).toEqual(local("main"));
});

test("lanes start after the branch column", () => {
  drawRows([{ ...row(0), lane: 0 }, { ...row(1), lane: 2, edges: [{ from: 2, to: 2, color: 0 }] }]);
  expect(calls.some((c) => c.name === "arc" && c.args[0] === 175 && c.args[1] === cyOf(0) && c.args[2] === 4.5)).toBe(true);
  expect(calls.some((c) => c.name === "arc" && c.args[0] === 203 && c.args[1] === cyOf(1) && c.args[2] === 4.5)).toBe(true);
});

test("each row has a band from its node to the column's edge and a bar where the message starts", () => {
  const result = drawRows([{ ...row(0), color: 1 }]);
  // Three lanes (8 + 3 * 14 = 50): the graph column is at its least, 56 px.
  expect(result.graphWidth).toBe(56);
  const edge = 160 + 56;
  const isBand = (c: Call) => c.name === "rect" && c.args[0] === 175 && c.args[1] === 1 && c.args[2] === edge - 175 && c.args[3] === ROW_HEIGHT - 2;
  const isBar = (c: Call) => c.name === "rect" && c.args[0] === edge && c.args[1] === 1 && c.args[2] === 2 && c.args[3] === ROW_HEIGHT - 2;
  expect(calls.some(isBand)).toBe(true);
  expect(calls.some(isBar)).toBe(true);
  const bandFill = after("rect", isBand).find((c) => c.name === "fill")!;
  expect(bandFill.fill).toBe("c1");
  expect(bandFill.alpha).toBe(0.16);
  const barFill = after("rect", isBar).find((c) => c.name === "fill")!;
  expect(barFill.fill).toBe("c1");
  expect(barFill.alpha).toBe(1);
  const subject = calls.find((c) => c.name === "fillText" && c.args[0] === "summary 0")!;
  expect(subject.args[1]).toBe(edge + 2 + 8);
});

test("a row with labels gets a line to its node's edge", () => {
  drawRows([{ ...withRefs([local("main")], 0), color: 2 }, row(1)]);
  // From the pill's right end: its local mark and gap, `main` and the padding.
  const move = calls.find((c) => c.name === "moveTo" && c.args[0] === 8 + 14 + 36 && c.args[1] === cyOf(0));
  expect(move).toBeTruthy();
  const rest = after("moveTo", (c) => c === move);
  expect(rest[1]).toMatchObject({ name: "lineTo", args: [175 - 4.5, cyOf(0)] });
  expect(rest.find((c) => c.name === "stroke")?.stroke).toBe("c2");
  expect(rest.find((c) => c.name === "stroke")?.alpha).toBe(1);
  // The row without labels gets none.
  expect(calls.some((c) => c.name === "lineTo" && c.args[0] === 175 - 4.5 && c.args[1] === cyOf(1))).toBe(false);
});

test("the frame's cost: bands and bars are batched by colour; text adds only the count", () => {
  const fills = (n: number) => {
    drawRows(Array.from({ length: n }, (_, i) => row(i)));
    // One fill per dot, and the rest are bands and bars.
    return count("fill") - n;
  };
  expect(fills(20)).toBe(fills(5));
  expect(fills(5)).toBe(2);
  // Per row: the pills placed, the count, the summary, the author and the date.
  drawRows([withRefs(["one", "two", "three", "four", "five", "six"].map(local))], { refsWidth: 80 });
  expect(count("fillText")).toBe(pillsOn(0).length + 1 + 3);
});

const refsOn = (head: string): Refs_Serialize => ({ head: { Branch: head }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] });

test("a switch between two branches at one commit redraws the tick", async () => {
  recordCalls();
  const refs: RefLabel[] = [{ name: "HEAD", kind: "Head" }, local("feature"), local("main")];
  core.rowAt = (i) => (i === 1 ? withRefs(refs, 1) : row(i));
  const { rerender } = render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refsOn("main")} refsWidth={160} />);
  await frame();
  await frame();
  await frame();
  expect(texts).toContain("✓ main");
  // Same rows; only the current branch changes.
  rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refsOn("feature")} refsWidth={160} />);
  await frame();
  expect(texts).toContain("✓ feature");
  expect(texts).not.toContain("✓ main");
});

test("a change of the branch column's width schedules one frame, drawn at the new width", async () => {
  recordCalls();
  const { rerender } = render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={160} />);
  await frame();
  await frame();
  await frame();
  expect(calls.some((c) => c.name === "arc" && c.args[0] === 175)).toBe(true);
  rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={200} />);
  expect(frames).toHaveLength(1);
  await frame();
  expect(calls.some((c) => c.name === "arc" && c.args[0] === 215)).toBe(true);
  expect(calls.some((c) => c.name === "arc" && c.args[0] === 175)).toBe(false);
});

test("the graph column's width is reported when it changes and not otherwise", async () => {
  recordCalls();
  // Row 100 uses lane 3.
  core.rowAt = (i) => (i === 100 ? { ...row(100), lane: 3, edges: [{ from: 3, to: 3, color: 0 }] } : row(i));
  const onGraphWidth = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={160} onGraphWidth={onGraphWidth} />);
  await frame();
  await frame();
  await frame();
  expect(onGraphWidth.mock.calls).toEqual([[56, true, 0]]);
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = 90 * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  await frame();
  // Four lanes seen: 8 + 4 * 14.
  expect(onGraphWidth.mock.calls).toEqual([
    [56, true, 0],
    [64, true, 0],
  ]);
  // A scroll that changes nothing reports nothing.
  scroller.scrollTop = 0;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  expect(onGraphWidth.mock.calls).toEqual([
    [56, true, 0],
    [64, true, 0],
  ]);
});

test("the menu by keyboard opens right of the branch column", async () => {
  const onMenu = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={() => {}} onMenu={onMenu} refsWidth={200} />);
  await frame();
  await frame();
  await frame();
  fireEvent.keyDown(screen.getByLabelText("Commit graph"), { key: "ContextMenu" });
  expect(onMenu).toHaveBeenCalledTimes(1);
  expect(onMenu.mock.calls[0][1]).toBe(200 + 48);
});

test("the menu by keyboard, with the selected row's page no longer in memory, asks for the row and opens on it", async () => {
  const onMenu = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(4).oid} onSelect={() => {}} onMenu={onMenu} />);
  await frame();
  await frame();
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  for (const at of [FAR, FAR / 2]) {
    scroller.scrollTop = at * ROW_HEIGHT;
    fireEvent.scroll(scroller);
    await frame();
    await frame();
  }
  commands.graphRows.mockClear();
  fireEvent.keyDown(scroller, { key: "ContextMenu" });
  await act(async () => {});
  expect(commands.graphRows).toHaveBeenCalledWith(3, 4, 5);
  expect(onMenu).toHaveBeenCalledTimes(1);
  expect(onMenu.mock.calls[0][0]).toEqual({ oid: row(4).oid, summary: "summary 4", isMerge: false });
  expect(scroller.scrollTop).toBe(4 * ROW_HEIGHT);
});

test("the menu by keyboard never opens on another commit at the selected row's number, while the view has not yet followed a newer graph", async () => {
  const onMenu = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={() => {}} onMenu={onMenu} />);
  await frame();
  await frame();
  await frame();
  // The core replaces the graph; the view's read of its length is still on its way.
  core = { generation: 1, rowAt: (i) => row(i + 500, "n"), indexOf: () => null };
  commands.graphLen.mockReturnValue(new Promise(() => {}));
  const scroller = screen.getByLabelText("Commit graph");
  scroller.scrollTop = FAR * ROW_HEIGHT;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  scroller.scrollTop = 0;
  fireEvent.scroll(scroller);
  await frame();
  await frame();
  fireEvent.keyDown(scroller, { key: "ContextMenu" });
  expect(onMenu).not.toHaveBeenCalledWith(expect.objectContaining({ oid: row(502).oid }), expect.anything(), expect.anything());
});

test("in a narrow graph author and date are not drawn, and nothing leaves its column", () => {
  for (const [width, refsWidth] of [
    [300, 160],
    [200, 360],
  ]) {
    const r = withRefs([local("main"), local("feature")]);
    const result = drawRows([r], { width, refsWidth });
    const what = `${width} / ${refsWidth}`;
    expect(result.meta, what).toBe(false);
    expect(result.graphWidth, what).toBeGreaterThanOrEqual(0);
    expect(filledTexts(), what).not.toContain("ana");
    expect(filledTexts(), what).not.toContain("0s");
    const edge = refsWidth + result.graphWidth;
    for (const p of pillsOn(0)) {
      expect(p.x, what).toBeGreaterThanOrEqual(8);
      expect(p.x + p.w, what).toBeLessThanOrEqual(refsWidth - 8);
    }
    for (const c of calls.filter((c) => c.name === "fillText")) {
      const x = c.args[1] as number;
      const s = c.args[0] as string;
      if (s.startsWith("summary")) {
        // The subject starts after the bar and ends inside the canvas.
        expect(x, what).toBeGreaterThanOrEqual(edge + 2);
        expect(x + s.length * 7, what).toBeLessThanOrEqual(width - 8);
      } else {
        // Labels and the count stay in the branch column.
        expect(x, what).toBeGreaterThanOrEqual(8);
        expect(x, what).toBeLessThan(refsWidth - 8);
      }
    }
  }
  // Wide: author and date where they were.
  const result = drawRows([row(0)], { width: 1000 });
  expect(result.meta).toBe(true);
  expect(calls.find((c) => c.name === "fillText" && c.args[0] === "ana")?.args[1]).toBe(1000 - 240);
  expect(calls.find((c) => c.name === "fillText" && c.args[0] === "0s")?.args[1]).toBe(1000 - 92);
});

test("whether author and date are drawn is reported when it changes", async () => {
  const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(300);
  const onGraphWidth = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={160} onGraphWidth={onGraphWidth} />);
  await frame();
  await frame();
  await frame();
  expect(onGraphWidth.mock.calls).toEqual([[56, false, 0]]);
  width.mockReturnValue(1000);
  fireEvent.scroll(screen.getByLabelText("Commit graph"));
  await frame();
  expect(onGraphWidth.mock.calls).toEqual([
    [56, false, 0],
    [56, true, 0],
  ]);
});

describe("dragging from the graph", () => {
  const refsOf = (head: string): Refs_Serialize => ({
    head: { Branch: head },
    locals: [],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    unborn_upstream: null,
    worktrees: [],
  });
  let dropped: Mock<(source: DragSource, at: DropAt, x: number, y: number) => void>;
  let stopTarget: () => void;
  let workingRow: HTMLElement;

  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    workingRow = document.createElement("div");
    workingRow.getBoundingClientRect = () => new DOMRect(0, -100, 800, ROW_HEIGHT);
    document.body.append(workingRow);
    dropped = vi.fn();
    const bench = { repoId: 3, refs: () => refsOf("main"), watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog() {} };
    stopTarget = setDropTarget(3, { bench, row: () => workingRow, drop: dropped });
  });
  afterEach(() => {
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    stopTarget();
    workingRow.remove();
    // A drop on the row leaves the ghost to the menu, which these tests do not open.
    showGhost(3, null);
  });

  const at = (index: number) => index * ROW_HEIGHT + 5;
  const scroller = () => screen.getByLabelText("Commit graph");
  /** Presses at (x, y in the graph) and moves `by` px to the right. */
  function press(x: number, y: number, by: number, over: Partial<PointerEventInit> = {}) {
    fireEvent.pointerDown(scroller(), { button: 0, clientX: x, clientY: y, pointerId: 1, ...over });
    fireEvent.pointerMove(scroller(), { clientX: x + by, clientY: y, pointerId: 1, buttons: 1 });
  }
  const source = () => currentDrag()?.source ?? null;

  async function showGraph(
    refs: () => Refs_Serialize | null = () => refsOf("main"),
    refsWidth = 160,
    labels: RefLabel[] = [
      { name: "HEAD", kind: "Head" },
      { name: "feature", kind: "Local" },
      { name: "main", kind: "Local" },
      { name: "v1", kind: "Tag" },
    ],
    // Row 3 is selected: a press on a row that is not selected starts a run, not a drag.
    selected: string | null = row(3).oid,
  ) {
    recordCalls();
    core.rowAt = (i) => (i === 3 ? { ...row(3), refs: labels } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={selected} onSelect={onSelect} onSwitch={onSwitch} refs={refs} refsWidth={refsWidth} />);
    await frame();
    await frame();
    await frame();
  }
  let onSelect: Mock<(oid: string | null) => void>;
  let onSwitch: Mock;
  beforeEach(() => {
    onSelect = vi.fn();
    onSwitch = vi.fn();
  });

  test("a press on the selected row moved 10 px drags its commit, by id", async () => {
    await showGraph();
    press(400, at(3), 10);
    expect(source()).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
  });

  test("a press on a bare row that is not selected, moved 10 px, drags nothing: it selects that row", async () => {
    await showGraph(undefined, undefined, undefined, null);
    press(400, at(3), 10);
    expect(source()).toBeNull();
    expect(onSelect).toHaveBeenCalledWith(row(3).oid);
    fireEvent.pointerUp(scroller(), { clientX: 410, clientY: at(3), pointerId: 1 });
  });

  test("a press on a branch's (the current one's included) or a tag's pill drags that reference; on HEAD's, the commit", async () => {
    // 200 px: room for both local pills, each with its local mark, and the tag.
    await showGraph(undefined, 200);
    // The current branch's pill comes first, ticked, in place of HEAD's.
    expect(textsOn(3).slice(0, 3)).toEqual(["✓ main", "feature", "v1"]);
    const [main, feature, tag] = pillsOn(3);
    press(feature.x + 2, at(3), 10);
    expect(source()).toEqual({ kind: "Ref", target: { kind: "Local", name: "feature", oid: row(3).oid, isHead: false } });
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    press(tag.x + tag.w - 1, at(3), 10);
    expect(source()).toEqual({ kind: "Ref", target: { kind: "Tag", name: "v1", oid: row(3).oid } });
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    // The ticked pill: the current branch, by name.
    for (const x of [main.x + 2, main.x + main.w - 1]) {
      press(x, at(3), 10);
      expect(source(), `at ${x}`).toEqual({ kind: "Ref", target: { kind: "Local", name: "main", oid: row(3).oid, isHead: true } });
      fireEvent.pointerUp(scroller(), { pointerId: 1 });
    }
    // The gap between pills, and the space right of the pills: the commit.
    for (const x of [feature.x - 2, tag.x + tag.w + 1, 199]) {
      press(x, at(3), 10);
      expect(source(), `at ${x}`).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
      fireEvent.pointerUp(scroller(), { pointerId: 1 });
    }
    // HEAD detached: HEAD's pill is drawn and drags the commit; so does the count.
    cleanup();
    await showGraph(() => ({ ...refsOf("main"), head: { Detached: row(3).oid } }));
    expect(textsOn(3).slice(0, 3)).toEqual(["HEAD", "feature", "+2"]);
    const [head] = pillsOn(3);
    const plus = calls.find((c) => c.name === "fillText" && c.args[0] === "+2")!;
    for (const x of [head.x + 2, (plus.args[1] as number) + 2]) {
      press(x, at(3), 10);
      expect(source(), `at ${x}`).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
      fireEvent.pointerUp(scroller(), { pointerId: 1 });
    }
  });

  test("with a ghost on the row, a press lands on the pill drawn there", async () => {
    await showGraph(() => refsOf("main"), 360);
    await ghost({ Moves: { to: row(3).oid, leaves: 0, joins: 0 } });
    // The ghost's pill first, then the row's own: at 360 every one fits.
    expect(textsOn(3).slice(0, 4)).toEqual(["main", "✓ main", "feature", "v1"]);
    const [ghostPill, , feature, tag] = pillsOn(3);
    // Without the ghost's pill counted these points would be v1 and nothing.
    press(feature.x + feature.w - 3, at(3), 10);
    expect(source()).toEqual({ kind: "Ref", target: { kind: "Local", name: "feature", oid: row(3).oid, isHead: false } });
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    // A drag ended away from the working row clears the ghost: it is shown again.
    await ghost({ Moves: { to: row(3).oid, leaves: 0, joins: 0 } });
    press(tag.x + tag.w - 1, at(3), 10);
    expect(source()).toEqual({ kind: "Ref", target: { kind: "Tag", name: "v1", oid: row(3).oid } });
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    // The ghost's own pill: the commit.
    await ghost({ Moves: { to: row(3).oid, leaves: 0, joins: 0 } });
    press(ghostPill.x + 2, at(3), 10);
    expect(source()).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    showGhost(3, null);
  });

  test("a narrower branch column moves the pills, and presses follow them", async () => {
    // 200 px: room for both local pills, each with its local mark, and the tag.
    await showGraph(undefined, 200);
    const before = pillsOn(3);
    cleanup();
    recordCalls();
    render(<GraphCanvas repoId={3} selectedOid={row(3).oid} onSelect={onSelect} refs={() => refsOf("main")} refsWidth={80} />);
    await frame();
    await frame();
    await frame();
    // At 80 px only the ticked pill, cut to leave room for the count, and the count fit: the
    // local mark is kept whole, so nothing of the name is left beside the tick.
    expect(textsOn(3).slice(0, 2)).toEqual(["✓ …", "+2"]);
    expect(pillsOn(3)).toHaveLength(1);
    // Where feature's pill was at 200 px is now the count or nothing: the commit.
    press(before[1].x + 2, at(3), 10);
    expect(source()).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
  });

  test("the scrollbar's 16 px, a row not loaded and the space below the last row start nothing", async () => {
    await showGraph();
    press(800 - 16, at(3), -10);
    expect(source()).toBeNull();
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    // Far below: the row exists but its data has not been asked for.
    scroller().scrollTop = 50_000 * ROW_HEIGHT;
    press(400, at(10), 10);
    expect(source()).toBeNull();
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    cleanup();
    commands.graphLen.mockResolvedValue(len({ known: 5 }));
    await showGraph();
    press(400, at(6), 10);
    expect(source()).toBeNull();
  });

  test("a press moved 3 px then clicked selects the row as before; a drag selects nothing", async () => {
    await showGraph();
    press(400, at(2), 3);
    expect(source()).toBeNull();
    fireEvent.pointerUp(scroller(), { clientX: 403, clientY: at(2), pointerId: 1 });
    fireEvent.click(scroller(), { clientX: 403, clientY: at(2) });
    expect(onSelect).toHaveBeenCalledWith(row(2).oid);
    onSelect.mockClear();
    // A drag of the commit just selected.
    press(400, at(2), 10);
    expect(source()).toEqual({ kind: "Commit", commit: { oid: row(2).oid, summary: "summary 2", isMerge: false } });
    fireEvent.pointerUp(scroller(), { clientX: 410, clientY: at(2), pointerId: 1 });
    fireEvent.click(scroller(), { clientX: 410, clientY: at(2) });
    expect(onSelect).not.toHaveBeenCalled();
  });

  /** A double-click at (x, y) as WebKit sends it: two presses and clicks, then the `dblclick`. */
  function doubleClick(x: number, y: number) {
    for (let i = 0; i < 2; i++) {
      fireEvent.pointerDown(scroller(), { button: 0, clientX: x, clientY: y, pointerId: 1 });
      fireEvent.pointerUp(scroller(), { button: 0, clientX: x, clientY: y, pointerId: 1 });
      fireEvent.click(scroller(), { clientX: x, clientY: y });
    }
    fireEvent.doubleClick(scroller(), { clientX: x, clientY: y });
  }

  test("a double-click on a local or a remote branch's pill asks to switch to it, the current one's too; each click still selects the row", async () => {
    const labels: RefLabel[] = [
      { name: "HEAD", kind: "Head" },
      { name: "feature", kind: "Local" },
      { name: "main", kind: "Local" },
      { name: "origin/feature", kind: "Remote" },
      { name: "v1", kind: "Tag" },
    ];
    await showGraph(() => refsOf("main"), 360, labels);
    expect(textsOn(3).slice(0, 4)).toEqual(["✓ main", "feature", "origin/feature", "v1"]);
    const [main, feature, remote] = pillsOn(3);
    doubleClick(feature.x + 2, at(3));
    expect(onSelect.mock.calls).toEqual([[row(3).oid], [row(3).oid]]);
    expect(onSwitch.mock.calls).toEqual([[{ kind: "Local", name: "feature", oid: row(3).oid, isHead: false }]]);
    expect(source()).toBeNull();
    doubleClick(remote.x + remote.w - 1, at(3));
    expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Remote", name: "origin/feature", oid: row(3).oid });
    // The ticked pill hands over the current branch; the menu's switch, which it has not, decides.
    doubleClick(main.x + 2, at(3));
    expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Local", name: "main", oid: row(3).oid, isHead: true });
    expect(onSwitch).toHaveBeenCalledTimes(3);
  });

  test("a double-click on a tag's pill, HEAD's, the count, the ghost's, a bare row or the scrollbar's column asks for nothing", async () => {
    await showGraph(() => refsOf("main"), 360);
    const [, , tag] = pillsOn(3);
    // A tag, the gap after the pills, the row's message, a row with no labels, the scrollbar's column.
    for (const [x, y] of [
      [tag.x + 2, at(3)],
      [tag.x + tag.w + 4, at(3)],
      [500, at(3)],
      [20, at(2)],
      [800 - 16, at(3)],
    ]) {
      fireEvent.doubleClick(scroller(), { clientX: x, clientY: y });
    }
    await ghost({ Moves: { to: row(3).oid, leaves: 0, joins: 0 } });
    const [ghostPill] = pillsOn(3);
    fireEvent.doubleClick(scroller(), { clientX: ghostPill.x + 2, clientY: at(3) });
    showGhost(3, null);
    cleanup();
    // HEAD detached: HEAD's pill and the count.
    await showGraph(() => ({ ...refsOf("main"), head: { Detached: row(3).oid } }));
    expect(textsOn(3).slice(0, 3)).toEqual(["HEAD", "feature", "+2"]);
    const [head] = pillsOn(3);
    const plus = calls.find((c) => c.name === "fillText" && c.args[0] === "+2")!;
    fireEvent.doubleClick(scroller(), { clientX: head.x + 2, clientY: at(3) });
    fireEvent.doubleClick(scroller(), { clientX: (plus.args[1] as number) + 2, clientY: at(3) });
    expect(onSwitch).not.toHaveBeenCalled();
  });

  test("another worktree's pill shows its folder's name; a double-click asks for that worktree, a press drags the commit", async () => {
    const linked = { path: "/r/app-feat", name: "app-feat", branch: "feature", head: row(3).oid, is_main: false, is_current: false, locked: false, missing: false };
    const refs = () => ({ ...refsOf("main"), worktrees: [linked] });
    await showGraph(refs, 360, [
      { name: "feature", kind: "Local" },
      { name: "/r/app-feat", kind: "Worktree" },
    ]);
    expect(textsOn(3).slice(0, 2)).toEqual(["feature", "app-feat"]);
    const [, pill] = pillsOn(3);
    doubleClick(pill.x + 2, at(3));
    expect(onSwitch.mock.calls).toEqual([
      [{ kind: "Worktree", path: "/r/app-feat", name: "app-feat", branch: "feature", isMain: false, isCurrent: false, locked: false, missing: false }],
    ]);
    press(pill.x + 2, at(3), 10);
    expect(source()).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
  });

  test("a drag, its release, then a double-click 400 ms later: the click after the drag is eaten, the double-click is not", async () => {
    // 200 px: room for `feature` with its local mark after the ticked pill.
    await showGraph(undefined, 200);
    const [, feature] = pillsOn(3);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      press(feature.x + 2, at(3), 10);
      expect(source()).not.toBeNull();
      fireEvent.pointerUp(scroller(), { clientX: feature.x + 12, clientY: at(3), pointerId: 1 });
      fireEvent.click(scroller(), { clientX: feature.x + 12, clientY: at(3) });
      expect(onSelect).not.toHaveBeenCalled();
      act(() => vi.advanceTimersByTime(400));
      doubleClick(feature.x + 2, at(3));
      expect(onSelect.mock.calls).toEqual([[row(3).oid], [row(3).oid]]);
      expect(onSwitch.mock.calls).toEqual([[{ kind: "Local", name: "feature", oid: row(3).oid, isHead: false }]]);
    } finally {
      vi.useRealTimers();
    }
  });

  /** A press at (x, y) with its `mousedown`; true when that mousedown's default was cancelled. */
  function pressDefaultCancelled(x: number, y: number, over: Partial<PointerEventInit> = {}) {
    fireEvent.pointerDown(scroller(), { button: 0, clientX: x, clientY: y, pointerId: 1, ...over });
    const kept = fireEvent.mouseDown(scroller(), { button: over.button ?? 0, clientX: x, clientY: y, ...over });
    fireEvent.pointerUp(scroller(), { clientX: x, clientY: y, pointerId: 1 });
    fireEvent.mouseUp(scroller(), { button: over.button ?? 0, clientX: x, clientY: y });
    return !kept;
  }

  test("a press that may become a drag cancels its mousedown's default and gives the graph the focus", async () => {
    await showGraph();
    (document.activeElement as HTMLElement | null)?.blur();
    expect(pressDefaultCancelled(400, at(3))).toBe(true);
    expect(document.activeElement).toBe(scroller());
  });

  test("a press that cannot become a drag keeps its mousedown's default", async () => {
    await showGraph();
    // The scrollbar's 16 px, a secondary button, a modifier key.
    expect(pressDefaultCancelled(800 - 16, at(3))).toBe(false);
    expect(pressDefaultCancelled(400, at(3), { button: 2 })).toBe(false);
    for (const key of ["metaKey", "ctrlKey", "shiftKey", "altKey"]) expect(pressDefaultCancelled(400, at(3), { [key]: true })).toBe(false);
    // A row whose data is not loaded.
    scroller().scrollTop = 50_000 * ROW_HEIGHT;
    expect(pressDefaultCancelled(400, at(10))).toBe(false);
  });

  test("a press that may become a drag, released within 4 px, still selects its row", async () => {
    await showGraph();
    fireEvent.pointerDown(scroller(), { button: 0, clientX: 400, clientY: at(2), pointerId: 1 });
    fireEvent.mouseDown(scroller(), { button: 0, clientX: 400, clientY: at(2) });
    fireEvent.pointerMove(scroller(), { clientX: 403, clientY: at(2), pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(scroller(), { clientX: 403, clientY: at(2), pointerId: 1 });
    fireEvent.mouseUp(scroller(), { button: 0, clientX: 403, clientY: at(2) });
    fireEvent.click(scroller(), { clientX: 403, clientY: at(2) });
    expect(onSelect).toHaveBeenCalledWith(row(2).oid);
  });

  test("a graph replaced during a drag: the drop still names the commit pressed", async () => {
    await showGraph();
    press(400, at(3), 10);
    core.generation = 1;
    core.rowAt = (i) => row(i, "n");
    await replaceGraph(1);
    await frame();
    await frame();
    fireEvent.pointerMove(scroller(), { clientX: 400, clientY: -90, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(scroller(), { clientX: 400, clientY: -90, pointerId: 1 });
    expect(dropped).toHaveBeenCalledWith({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } }, { kind: "Working" }, 400, -90);
  });

  /** Row 3 at 360 px: the ticked `main`, `feature`, `origin/feature`, `v1`. */
  async function showWide(refs: () => Refs_Serialize | null = () => refsOf("main")) {
    recordCalls();
    core.rowAt = (i) =>
      i === 3
        ? {
            ...row(3),
            refs: [
              { name: "HEAD", kind: "Head" },
              { name: "feature", kind: "Local" },
              { name: "main", kind: "Local" },
              { name: "origin/feature", kind: "Remote" },
              { name: "v1", kind: "Tag" },
            ],
          }
        : row(i);
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} refs={refs} refsWidth={360} />);
    await frame();
    await frame();
    await frame();
  }
  const branchAt = (name: string, current = false): DropAt => ({ kind: "Branch", name, current });

  test("the graph's surface answers a local branch's pill, the current one's too, a remote branch's, and nothing else", async () => {
    await showWide();
    expect(textsOn(3).slice(0, 4)).toEqual(["✓ main", "feature", "origin/feature", "v1"]);
    const [main, feature, remote, tag] = pillsOn(3);
    expect(dropAt(3, feature.x + 2, at(3))).toEqual(branchAt("feature"));
    expect(dropAt(3, main.x + main.w - 1, at(3))).toEqual(branchAt("main", true));
    // A remote branch takes a local branch's push (remotes design).
    expect(dropAt(3, remote.x + 2, at(3))).toEqual({ kind: "RemoteBranch", name: "origin/feature" });
    // A tag, between pills, right of them, another row, the scrollbar.
    for (const x of [tag.x + 2, feature.x - 2, tag.x + tag.w + 2, 359]) expect(dropAt(3, x, at(3)), `at ${x}`).toBeNull();
    expect(dropAt(3, feature.x + 2, at(4))).toBeNull();
    expect(dropAt(3, 800 - 16, at(3))).toBeNull();
    // The ghost's pill.
    await ghost({ Moves: { to: row(3).oid, leaves: 0, joins: 0 } });
    const [ghostPill, , moved] = pillsOn(3);
    expect(dropAt(3, ghostPill.x + 2, at(3))).toBeNull();
    expect(dropAt(3, moved.x + 2, at(3))).toEqual(branchAt("feature"));
    showGhost(3, null);
    // Under an open diff the graph is inert: it answers nothing.
    scroller().parentElement!.parentElement!.setAttribute("inert", "");
    expect(dropAt(3, feature.x + 2, at(3))).toBeNull();
    scroller().parentElement!.parentElement!.removeAttribute("inert");
    // Unregistered with the view.
    cleanup();
    expect(dropAt(3, feature.x + 2, at(3))).toBeNull();
  });

  test("the graph's surface answers nothing on the count", async () => {
    // At 120 px: the ticked main, then the count of what is left.
    await showGraph(() => refsOf("main"), 120);
    expect(textsOn(3).slice(0, 2)).toEqual(["✓ main", "+2"]);
    const plus = calls.find((c) => c.name === "fillText" && (c.args[0] as string).startsWith("+"))!;
    expect(dropAt(3, (plus.args[1] as number) + 2, at(3))).toBeNull();
  });

  test("the graph's surface answers nothing outside its visible box: above, below, left, right; nor while inert", async () => {
    recordCalls();
    // `feature` on row 3 and on row 30, which lies below a box 600 px tall.
    core.rowAt = (i) => (i === 3 || i === 30 ? { ...row(i), refs: [{ name: "feature", kind: "Local" }] } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} refs={() => refsOf("main")} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    const [feature] = pillsOn(3);
    const LEFT = 50;
    const TOP = 100;
    scroller().getBoundingClientRect = () => new DOMRect(LEFT, TOP, 800, VIEWPORT);
    const x = LEFT + feature.x + 2;
    expect(dropAt(3, x, TOP + at(3))).toEqual(branchAt("feature"));
    // Below the box: the point maps to row 30, out of view.
    expect(dropAt(3, x, TOP + at(30))).toBeNull();
    // Scrolled four rows: row 3 is hidden above the box, and a point above the box maps to it.
    scroller().scrollTop = 4 * ROW_HEIGHT;
    fireEvent.scroll(scroller());
    await frame();
    expect(dropAt(3, x, TOP - 20)).toBeNull();
    expect(dropAt(3, x, TOP - 1)).toBeNull();
    // Row 30 in view again inside the box answers; left and right of the branch column do not.
    const y30 = TOP + at(30) - 4 * ROW_HEIGHT - VIEWPORT / 2;
    scroller().scrollTop = 4 * ROW_HEIGHT + VIEWPORT / 2;
    fireEvent.scroll(scroller());
    await frame();
    expect(dropAt(3, x, y30)).toEqual(branchAt("feature"));
    expect(dropAt(3, LEFT - 1, y30)).toBeNull();
    expect(dropAt(3, LEFT + 160, y30)).toBeNull();
    // Inert under an open diff.
    scroller().parentElement!.parentElement!.setAttribute("inert", "");
    expect(dropAt(3, x, y30)).toBeNull();
  });

  /** The rings drawn in the last frame: accent round rects 22 px tall. */
  const rings = () => calls.filter((c) => c.name === "roundRect" && c.args[3] === 22);

  test("dragged over a branch's pill, the graph rings it; moved off, the ring goes", async () => {
    stopTarget();
    const bench = {
      repoId: 3,
      refs: () => ({
        ...refsOf("main"),
        locals: [
          { name: "feature", oid: row(3).oid, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
          { name: "main", oid: row(3).oid, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null },
        ],
      }),
      watch: () => ({ signal: new AbortController().signal, stop() {} }),
      openDialog() {},
    };
    stopTarget = setDropTarget(3, { bench, row: () => workingRow, drop: dropped });
    await showWide(bench.refs);
    const [, feature, , tag] = pillsOn(3);
    expect(rings()).toHaveLength(0);
    press(tag.x + 2, at(3), 10);
    fireEvent.pointerMove(scroller(), { clientX: feature.x + 4, clientY: at(3), pointerId: 1, buttons: 1 });
    await frame();
    expect(currentDrag()?.over).toEqual(branchAt("feature"));
    const [ring] = rings();
    expect(rings()).toHaveLength(1);
    expect(ring.args).toEqual([feature.x - 2, cyOf(3) - 11, feature.w + 4, 22, 11]);
    fireEvent.pointerMove(scroller(), { clientX: 400, clientY: at(3), pointerId: 1, buttons: 1 });
    await frame();
    expect(rings()).toHaveLength(0);
    fireEvent.pointerUp(scroller(), { clientX: 400, clientY: at(3), pointerId: 1 });
  });

  describe("the drop acts on the target marked (B118 fix round)", () => {
    const FAR = 5000;
    const LABELS: RefLabel[] = [
      { name: "HEAD", kind: "Head" },
      { name: "feature", kind: "Local" },
      { name: "main", kind: "Local" },
      { name: "v1", kind: "Tag" },
    ];
    const local = (name: string, oid: string, isHead = false) => ({ name, oid, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: isHead, worktree: null });
    async function wide() {
      stopTarget();
      const bench = {
        repoId: 3,
        refs: () => ({ ...refsOf("main"), locals: [local("feature", row(FAR + 3).oid), local("main", row(3).oid, true)] }),
        watch: () => ({ signal: new AbortController().signal, stop() {} }),
        openDialog() {},
      };
      stopTarget = setDropTarget(3, { bench, row: () => workingRow, drop: dropped });
      await showWide(bench.refs);
    }

    test("a release over a pill that was never marked drops nothing", async () => {
      await wide();
      const [, feature, , tag] = pillsOn(3);
      press(tag.x + 2, at(3), 10);
      fireEvent.pointerMove(scroller(), { clientX: 400, clientY: at(3), pointerId: 1, buttons: 1 });
      await frame();
      expect(currentDrag()?.over).toBeNull();
      // Released over feature's pill with no move there first: it was never marked.
      fireEvent.pointerUp(scroller(), { clientX: feature.x + 4, clientY: at(3), pointerId: 1 });
      expect(dropped).not.toHaveBeenCalled();
    });

    test("rows arriving under a still pointer after a wheel scroll mark the pill there; a release then drops on it", async () => {
      await wide();
      const [, feature, , tag] = pillsOn(3);
      // The far page is held until the test lets it go.
      let release!: () => void;
      const base = commands.graphRows.getMockImplementation()!;
      commands.graphRows.mockImplementation((id: number, start: number, end: number) =>
        start >= FAR - PAGE_SIZE && start < FAR + PAGE_SIZE ? new Promise((r) => (release = () => r(base(id, start, end)))) : base(id, start, end),
      );
      core.rowAt = (i) => (i === 3 || i === FAR + 3 ? { ...row(i), refs: LABELS } : row(i));
      press(tag.x + 2, at(3), 10);
      fireEvent.pointerMove(scroller(), { clientX: feature.x + 4, clientY: at(3), pointerId: 1, buttons: 1 });
      await frame();
      expect(currentDrag()?.over).toEqual(branchAt("feature"));
      // A wheel scroll onto rows not loaded yet: nothing is under the pointer, so nothing is marked.
      scroller().scrollTop = FAR * ROW_HEIGHT;
      fireEvent.scroll(scroller());
      await frame();
      expect(currentDrag()?.over).toBeNull();
      // The rows arrive and are drawn: the pill under the still pointer is marked.
      await act(async () => release());
      await frame();
      await frame();
      expect(currentDrag()?.over).toEqual(branchAt("feature"));
      fireEvent.pointerUp(scroller(), { clientX: feature.x + 4, clientY: at(3), pointerId: 1 });
      expect(dropped).toHaveBeenCalledWith(expect.objectContaining({ kind: "Ref" }), branchAt("feature"), feature.x + 4, at(3));
    });
  });
});

test("with a target, the frame rings that branch's pill on that row only; with none, no ring", () => {
  const a = withRefs([local("main"), local("feature")], 0);
  // Another row with a pill of the same name: not the target's commit.
  const b = withRefs([local("feature")], 1);
  drawRows([a, b], { target: null });
  const plain = count("roundRect");
  expect(plain).toBe(3);
  drawRows([a, b], { target: { oid: a.oid, name: "feature" } });
  expect(count("roundRect")).toBe(plain + 1);
  const ring = calls.filter((c) => c.name === "roundRect").find((c) => c.args[3] === 22)!;
  const feature = pillsOn(0)[1];
  expect(ring.args).toEqual([feature.x - 2, cyOf(0) - 11, feature.w + 4, 22, 11]);
  expect(ring.stroke).toBe("accent");
  expect(after("roundRect", (c) => c === ring).find((c) => c.name === "stroke")?.stroke).toBe("accent");
  // A target on a row whose labels do not name it: no ring.
  drawRows([a, b], { target: { oid: b.oid, name: "main" } });
  expect(count("roundRect")).toBe(plain);
});

test("on the ringed row the ring is stroked after the connector line, so the line does not cross it", () => {
  const a = withRefs([local("main"), local("feature")], 0);
  drawRows([a], { target: { oid: a.oid, name: "feature" } });
  const ring = calls.findIndex((c) => c.name === "roundRect" && c.args[3] === 22);
  const connector = calls.map((c, i) => (c.name === "lineTo" && c.args[1] === cyOf(0) ? i : -1)).reduce((a, b) => Math.max(a, b), -1);
  expect(connector).toBeGreaterThan(-1);
  expect(ring).toBeGreaterThan(connector);
  expect(calls.slice(ring).find((c) => c.name === "stroke")?.stroke).toBe("accent");
});

test("the graph column is at least 56 px, grows with the lanes, and keeps the 40 % cap in a narrow graph", () => {
  expect(graphColumnWidth(1, 800, 160)).toBe(56);
  expect(graphColumnWidth(3, 800, 160)).toBe(56);
  // 8 + 10 * 14.
  expect(graphColumnWidth(10, 2000, 160)).toBe(148);
  // 40 % of the 100 px the branch column leaves.
  expect(graphColumnWidth(1, 260, 160)).toBe(40);
  expect(graphColumnWidth(10, 260, 160)).toBe(40);
  expect(graphColumnWidth(1, 100, 160)).toBe(0);
});

test("the scroller's scrollbar width joins the graph column's report, made when it changes", async () => {
  const outer = vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(815);
  const onGraphWidth = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refsWidth={160} onGraphWidth={onGraphWidth} />);
  await frame();
  await frame();
  await frame();
  expect(onGraphWidth.mock.calls).toEqual([[56, true, 15]]);
  // An overlay scrollbar takes no room.
  outer.mockReturnValue(800);
  fireEvent.scroll(screen.getByLabelText("Commit graph"));
  await frame();
  expect(onGraphWidth.mock.calls).toEqual([
    [56, true, 15],
    [56, true, 0],
  ]);
  fireEvent.scroll(screen.getByLabelText("Commit graph"));
  await frame();
  expect(onGraphWidth).toHaveBeenCalledTimes(2);
});

test("pills are 18 px tall in the 28 px row: round, a tag's square, a ghost's round too", () => {
  const r = withRefs([local("ma"), { name: "v1", kind: "Tag" }]);
  drawRows([r], { refsWidth: 360, ghost: { label: { oid: r.oid, text: "gy" }, parents: [] } });
  const pills = calls.filter((c) => c.name === "roundRect");
  expect(pills).toHaveLength(3);
  for (const p of pills) {
    expect(p.args[1]).toBe(cyOf(0) - 9);
    expect(p.args[3]).toBe(18);
  }
  // Drawn in order: the ghost's, the local branch's, the tag's.
  expect(pills.map((p) => p.args[4])).toEqual([9, 9, 1]);
});

describe("hovering the branch column", () => {
  const refsOf = (head: string): Refs_Serialize => ({ head: { Branch: head }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] });
  const LONG = "2026-12-21-memegit-look";
  /** Row 3 (and 20, near the bottom): the ticked `main`, then more than 160 px holds. */
  const many: RefLabel[] = [
    { name: "HEAD", kind: "Head" },
    { name: "main", kind: "Local" },
    { name: LONG, kind: "Local" },
    { name: `origin/${LONG}`, kind: "Remote" },
    { name: "v1", kind: "Tag" },
  ];
  const scroller = () => screen.getByLabelText("Commit graph");
  const card = () => document.querySelector<HTMLElement>("[data-hover-card]");
  const pills = () => [...card()!.querySelectorAll<HTMLElement>("[data-label-index]")];
  /** The y of row `index`, inside it. */
  const at = (index: number) => index * ROW_HEIGHT + 10;
  const move = (x: number, y: number, over: Partial<PointerEventInit> = {}) =>
    fireEvent.pointerMove(scroller(), { clientX: x, clientY: y, buttons: 0, pointerId: 1, ...over });
  const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));
  let onMenu: Mock;
  let onRefMenu: Mock;
  let onSelect: Mock;
  let onSwitch: Mock;

  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    onMenu = vi.fn();
    onRefMenu = vi.fn();
    onSelect = vi.fn();
    onSwitch = vi.fn();
  });
  afterEach(() => {
    vi.useRealTimers();
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
  });

  /** Shows the graph at 160 px with `main` current (`selected` selected), then fakes the timers. */
  async function show(selected: string | null = null) {
    core.rowAt = (i) => {
      if (i === 3 || i === 20) return { ...row(i), refs: many };
      if (i === 4) return { ...row(4), refs: [{ name: `${LONG}-hover`, kind: "Local" }] };
      if (i === 5) return { ...row(5), refs: [{ name: "dev", kind: "Local" }] };
      return row(i);
    };
    render(<GraphCanvas repoId={3} selectedOid={selected} onSelect={onSelect} onMenu={onMenu} onRefMenu={onRefMenu} onSwitch={onSwitch} refs={() => refsOf("main")} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  }

  test("a row with a cut pill or a count shows every label in full after 120 ms, and not before", async () => {
    await show();
    move(40, at(3));
    await wait(119);
    expect(card()).toBeNull();
    await wait(1);
    expect(pills().map((p) => p.textContent)).toEqual(["✓ main", LONG, `origin/${LONG}`, "v1"]);
    expect(card()!.getAttribute("aria-hidden")).toBe("true");
    // Its first pill sits where the row's first pill is drawn: 8 px in, 5 px down the row.
    expect(card()!.style.left).toBe("3px");
    expect(card()!.style.top).toBe(`${3 * ROW_HEIGHT}px`);
    // A row whose only pill is cut.
    move(40, at(4));
    expect(card()).toBeNull();
    await wait(120);
    expect(pills().map((p) => p.textContent)).toEqual([`${LONG}-hover`]);
  });

  test("a row whose labels all fit, and a row with none, never show a card", async () => {
    await show();
    move(40, at(5));
    await wait(500);
    expect(card()).toBeNull();
    move(40, at(6));
    await wait(500);
    expect(card()).toBeNull();
  });

  test("moving to the graph side, scrolling and a key hide it", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    expect(card()).not.toBeNull();
    move(400, at(3));
    expect(card()).toBeNull();
    move(40, at(3));
    await wait(120);
    expect(card()).not.toBeNull();
    fireEvent.scroll(scroller());
    expect(card()).toBeNull();
    move(40, at(3));
    await wait(120);
    expect(card()).not.toBeNull();
    fireEvent.keyDown(window, { key: "a" });
    expect(card()).toBeNull();
    // A move on the graph side clears the timer of a row left before 120 ms.
    move(40, at(4));
    await wait(60);
    move(400, at(4));
    await wait(200);
    expect(card()).toBeNull();
  });

  test("with a button down nothing shows", async () => {
    await show();
    move(40, at(3), { buttons: 1 });
    await wait(500);
    expect(card()).toBeNull();
  });

  test("moving from the row onto the card keeps it; leaving the card hides it, unless back onto the row's part of the column", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    const shown = card()!;
    fireEvent.pointerLeave(scroller(), { relatedTarget: pills()[1], clientX: 40, clientY: at(3) });
    expect(card()).toBe(shown);
    // Back onto the same row's part of the column: kept.
    fireEvent.pointerLeave(shown, { relatedTarget: scroller(), clientX: 150, clientY: at(3) });
    expect(card()).toBe(shown);
    // Out of the graph: gone.
    fireEvent.pointerLeave(shown, { relatedTarget: document.body, clientX: 40, clientY: -40 });
    expect(card()).toBeNull();
    // Onto another row: gone too.
    move(40, at(4));
    await wait(120);
    fireEvent.pointerLeave(card()!, { relatedTarget: scroller(), clientX: 40, clientY: at(6) });
    expect(card()).toBeNull();
    // Leaving the graph for anything but the card hides it.
    move(40, at(3));
    await wait(120);
    fireEvent.pointerLeave(scroller(), { relatedTarget: document.body, clientX: 40, clientY: -40 });
    expect(card()).toBeNull();
  });

  test("a second move on the same row changes nothing: no restarted timer, the same card", async () => {
    await show();
    move(40, at(3));
    await wait(100);
    move(60, at(3) + 5);
    await wait(20);
    const shown = card();
    expect(shown).not.toBeNull();
    const timers = vi.getTimerCount();
    move(80, at(3));
    expect(card()).toBe(shown);
    expect(vi.getTimerCount()).toBe(timers);
  });

  test("a press on a card pill drags that reference, the current branch's included; on the card's empty part, the selected row's commit", async () => {
    await show(row(3).oid);
    const commit = { kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } };
    const drag = (target: Element) => {
      fireEvent.pointerDown(target, { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
      fireEvent.pointerMove(scroller(), { clientX: 50, clientY: at(3), pointerId: 1, buttons: 1 });
    };
    move(40, at(3));
    await wait(120);
    drag(pills()[1]);
    expect(currentDrag()?.source).toEqual({ kind: "Ref", target: { kind: "Local", name: LONG, oid: row(3).oid, isHead: false } });
    // The card hides when the drag starts.
    expect(card()).toBeNull();
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    for (const which of [0, 2, 3, -1]) {
      move(400, at(3));
      move(40, at(3));
      await wait(120);
      drag(which < 0 ? card()! : pills()[which]);
      const expected = [
        { kind: "Ref", target: { kind: "Local", name: "main", oid: row(3).oid, isHead: true } },
        null,
        { kind: "Ref", target: { kind: "Remote", name: `origin/${LONG}`, oid: row(3).oid } },
        { kind: "Ref", target: { kind: "Tag", name: "v1", oid: row(3).oid } },
      ];
      expect(currentDrag()?.source, `pill ${which}`).toEqual(which < 0 ? commit : expected[which]);
      fireEvent.pointerUp(scroller(), { pointerId: 1 });
    }
  });

  test("a worktree's pill in the card says Worktree at PATH and its branch", async () => {
    const linked = { path: `/r/${LONG}`, name: LONG, branch: "feature", head: row(3).oid, is_main: false, is_current: false, locked: false, missing: false };
    core.rowAt = (i) => (i === 3 ? { ...row(3), refs: [{ name: `/r/${LONG}`, kind: "Worktree" }, { name: "dev", kind: "Local" }] } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onRefMenu={onRefMenu} refs={() => ({ ...refsOf("main"), worktrees: [linked] })} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(40, at(3));
    await wait(120);
    expect(pills().map((p) => p.textContent)).toEqual([`Worktree at /r/${LONG}, on feature`, "dev"]);
  });

  test("a label's name in the card shows hidden characters and line breaks as code points", async () => {
    const name = `${LONG}\u202E\u200B\n`;
    core.rowAt = (i) => (i === 3 ? { ...row(3), refs: [{ name, kind: "Local" }] } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onRefMenu={onRefMenu} refs={() => refsOf("main")} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(40, at(3));
    await wait(120);
    expect(pills().map((p) => p.textContent)).toEqual([`${LONG}[U+202E][U+200B][U+000A]`]);
    expect(pills()[0].dataset.name).toBe(`${LONG}[U+202E][U+200B][U+000A]`);
  });

  test("the main worktree's pill in the card says Main worktree at PATH, seen from a linked worktree's tab", async () => {
    const main = { path: `/r/${LONG}`, name: LONG, branch: "main", head: row(3).oid, is_main: true, is_current: false, locked: false, missing: false };
    core.rowAt = (i) => (i === 3 ? { ...row(3), refs: [{ name: `/r/${LONG}`, kind: "Worktree" }, { name: "dev", kind: "Local" }] } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onRefMenu={onRefMenu} refs={() => ({ ...refsOf("main"), worktrees: [main] })} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(40, at(3));
    await wait(120);
    expect(pills().map((p) => p.textContent)).toEqual([`Main worktree at /r/${LONG}, on main`, "dev"]);
  });

  test("a secondary click on a card's pill opens that reference's menu at the pointer and hides the card; on its empty part, the row's", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    const shown = fireEvent.contextMenu(pills()[2], { clientX: 70, clientY: 95 });
    expect(shown).toBe(false);
    expect(onRefMenu).toHaveBeenCalledWith({ kind: "Remote", name: `origin/${LONG}`, oid: row(3).oid }, 70, 95);
    expect(onMenu).not.toHaveBeenCalled();
    expect(card()).toBeNull();
    // The ticked pill is the current branch's.
    move(400, at(3));
    move(40, at(3));
    await wait(120);
    fireEvent.contextMenu(pills()[0], { clientX: 30, clientY: 90 });
    expect(onRefMenu).toHaveBeenLastCalledWith({ kind: "Local", name: "main", oid: row(3).oid, isHead: true }, 30, 90);
    move(400, at(3));
    move(40, at(3));
    await wait(120);
    fireEvent.contextMenu(card()!, { clientX: 150, clientY: 92 });
    expect(onMenu).toHaveBeenCalledWith({ oid: row(3).oid, summary: "summary 3", isMerge: false }, 150, 92);
    expect(card()).toBeNull();
  });

  test("a right press on the card or the row keeps the card and starts no click series on it", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    const shown = card();
    fireEvent.pointerDown(pills()[1], { button: 2, buttons: 2, clientX: 40, clientY: at(3), pointerId: 1 });
    fireEvent.pointerDown(scroller(), { button: 2, buttons: 2, clientX: 400, clientY: at(3), pointerId: 1 });
    fireEvent.pointerDown(scroller(), { button: 0, ctrlKey: true, buttons: 1, clientX: 400, clientY: at(3), pointerId: 1 });
    expect(card()).toBe(shown);
    expect(onSelect).not.toHaveBeenCalled();
  });

  test("off macOS a Control-press outside the card is a primary press: it hides the card; on macOS it does not", async () => {
    await show();
    move(40, at(4));
    await wait(120);
    fireEvent.pointerDown(document.body, { button: 0, ctrlKey: true });
    expect(card()).not.toBeNull();
    setOsForTests("windows");
    fireEvent.pointerDown(document.body, { button: 0, ctrlKey: true });
    expect(card()).toBeNull();
  });

  test("a press outside the card hides it; a press on it does not", async () => {
    await show();
    move(40, at(4));
    await wait(120);
    fireEvent.pointerDown(card()!, { button: 2 });
    expect(card()).not.toBeNull();
    fireEvent.pointerDown(document.body, { button: 0 });
    expect(card()).toBeNull();
  });

  test("near the bottom edge the card grows upward from the row", async () => {
    await show();
    // Row 20's top is 560 px in a 600 px view; four pills take 6 + 4 * 22 = 94 px.
    move(40, at(20));
    await wait(120);
    expect(pills()).toHaveLength(4);
    expect(card()!.style.top).toBe(`${21 * ROW_HEIGHT - 94}px`);
  });

  test("a wheel over the card scrolls the graph, which hides the card", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    fireEvent.wheel(card()!, { deltaY: 84, deltaMode: 0 });
    expect(scroller().scrollTop).toBe(84);
    fireEvent.scroll(scroller());
    expect(card()).toBeNull();
  });

  test("a click on the card chooses its row", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    fireEvent.click(pills()[3]);
    expect(onSelect).toHaveBeenCalledWith(row(3).oid);
  });

  test("a double-click on a card's local or remote branch pill asks to switch to it and hides the card; each click still chooses the row", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    const pill = pills()[1];
    for (let i = 0; i < 2; i++) {
      fireEvent.pointerDown(pill, { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
      fireEvent.pointerUp(pill, { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
      fireEvent.click(pill);
    }
    expect(card()).not.toBeNull();
    fireEvent.doubleClick(pill);
    expect(onSelect.mock.calls).toEqual([[row(3).oid], [row(3).oid]]);
    expect(onSwitch.mock.calls).toEqual([[{ kind: "Local", name: LONG, oid: row(3).oid, isHead: false }]]);
    expect(card()).toBeNull();
    move(400, at(3));
    move(40, at(3));
    await wait(120);
    fireEvent.doubleClick(pills()[2]);
    expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Remote", name: `origin/${LONG}`, oid: row(3).oid });
    expect(card()).toBeNull();
  });

  test("a double-click whose first click on the card scrolled its row into view, hiding the card, does not land on the row under it", async () => {
    core.rowAt = (i) => (i === 0 ? { ...row(0), refs: many } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onSwitch={onSwitch} refs={() => refsOf("main")} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // Row 0 is partly scrolled out: a click on its card scrolls it into view.
    scroller().scrollTop = 10;
    fireEvent.scroll(scroller());
    move(40, 5);
    await wait(120);
    fireEvent.click(pills()[1], { detail: 1 });
    expect(scroller().scrollTop).toBe(0);
    fireEvent.scroll(scroller());
    expect(card()).toBeNull();
    // The second click and the double-click land on the scroller, over row 0's `✓ main`:
    // the second click of a series begun on the card selects nothing either.
    fireEvent.click(scroller(), { clientX: 20, clientY: 15, detail: 2 });
    fireEvent.doubleClick(scroller(), { clientX: 20, clientY: 15, detail: 2 });
    expect(onSelect.mock.calls).toEqual([[row(0).oid]]);
    expect(onSwitch).not.toHaveBeenCalled();
    // A double-click begun on the row afterwards is the row's.
    fireEvent.click(scroller(), { clientX: 20, clientY: 15, detail: 1 });
    fireEvent.click(scroller(), { clientX: 20, clientY: 15, detail: 2 });
    fireEvent.doubleClick(scroller(), { clientX: 20, clientY: 15, detail: 2 });
    expect(onSwitch).toHaveBeenCalledWith({ kind: "Local", name: "main", oid: row(0).oid, isHead: true });
  });

  test("the second click of a series begun on the card does not select the row that lies under it", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    fireEvent.click(pills()[3], { detail: 1 });
    expect(onSelect.mock.calls).toEqual([[row(3).oid]]);
    // The card has gone (say a scroll); the second click lands on row 4, under where the pill was.
    fireEvent.scroll(scroller());
    fireEvent.click(scroller(), { clientX: 40, clientY: at(4), detail: 2 });
    expect(onSelect.mock.calls).toEqual([[row(3).oid]]);
    // A new series on the row selects as ever.
    fireEvent.click(scroller(), { clientX: 40, clientY: at(4), detail: 1 });
    expect(onSelect).toHaveBeenLastCalledWith(row(4).oid);
  });

  test("a double-click on the card's current branch pill keeps the card", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    expect(pills()[0].textContent).toBe("✓ main");
    fireEvent.doubleClick(pills()[0]);
    expect(card()).not.toBeNull();
  });

  test("a double-click on the card's pill of the current branch's remote branch, or with nothing to switch with, keeps the card", async () => {
    for (const wired of [true, false]) {
      core.rowAt = (i) => (i === 3 ? { ...row(i), refs: many } : row(i));
      const { unmount } = render(
        <GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onSwitch={wired ? onSwitch : undefined} refs={() => refsOf(wired ? LONG : "main")} refsWidth={160} />,
      );
      await frame();
      await frame();
      await frame();
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      move(40, at(3));
      await wait(120);
      // On `LONG`, its remote branch switches to nothing; with no `onSwitch`, no pill switches.
      const pill = pills().find((p) => p.dataset.name === (wired ? `origin/${LONG}` : LONG))!;
      fireEvent.doubleClick(pill);
      expect(card(), String(wired)).not.toBeNull();
      vi.useRealTimers();
      unmount();
    }
  });

  test("a double-click on a card's pill whose switch the owner says ran nothing keeps the card; one it says ran hides it", async () => {
    for (const ran of [false, true]) {
      core.rowAt = (i) => (i === 3 ? { ...row(i), refs: many } : row(i));
      const { unmount } = render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} onSwitch={() => ran} refs={() => refsOf("main")} refsWidth={160} />);
      await frame();
      await frame();
      await frame();
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      move(40, at(3));
      await wait(120);
      fireEvent.doubleClick(pills().find((p) => p.dataset.name === LONG)!);
      expect(card() === null, String(ran)).toBe(ran);
      vi.useRealTimers();
      unmount();
    }
  });

  test("the card does not show while the graph is inert or a menu is open, asked when it would show", async () => {
    await show();
    move(40, at(3));
    // The cover lands while the card is pending.
    scroller().parentElement!.setAttribute("inert", "");
    const removed = vi.spyOn(window, "removeEventListener");
    await wait(120);
    expect(card()).toBeNull();
    // Its key and press listeners go with it.
    expect(removed.mock.calls.map(([type]) => type).sort()).toEqual(["keydown", "pointerdown"]);
    removed.mockRestore();
    scroller().parentElement!.removeAttribute("inert");
    move(400, at(3));
    const menu = document.createElement("div");
    menu.setAttribute("role", "menu");
    document.body.append(menu);
    move(40, at(3));
    await wait(120);
    expect(card()).toBeNull();
    menu.remove();
    move(400, at(3));
    move(40, at(3));
    await wait(120);
    expect(card()).not.toBeNull();
  });

  test("a scroll with no card pending or shown removes no listener", async () => {
    await show();
    const removed = vi.spyOn(window, "removeEventListener");
    fireEvent.scroll(scroller());
    expect(removed).not.toHaveBeenCalled();
    move(40, at(3));
    fireEvent.scroll(scroller());
    expect(removed.mock.calls.map(([type]) => type).sort()).toEqual(["keydown", "pointerdown"]);
  });

  test("a double-click on a card's tag pill or its empty part asks for nothing and keeps the card", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    fireEvent.doubleClick(pills()[3]);
    fireEvent.doubleClick(card()!);
    expect(onSwitch).not.toHaveBeenCalled();
    expect(card()).not.toBeNull();
  });

  test("a press on the card's empty part of a row that is not selected starts a run there, as on the row", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    fireEvent.pointerDown(card()!, { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
    fireEvent.pointerMove(scroller(), { clientX: 50, clientY: at(3), pointerId: 1, buttons: 1 });
    expect(currentDrag()).toBeNull();
    expect(onSelect).toHaveBeenCalledWith(row(3).oid);
    expect(card()).toBeNull();
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
  });

  test("a press within the 120 ms cancels the card, and the press selects the row as on the row", async () => {
    await show();
    move(40, at(3));
    await wait(60);
    fireEvent.pointerDown(scroller(), { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
    await wait(200);
    expect(card()).toBeNull();
    fireEvent.pointerUp(scroller(), { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
    fireEvent.click(scroller(), { clientX: 40, clientY: at(3) });
    expect(onSelect).toHaveBeenCalledWith(row(3).oid);
    expect(card()).toBeNull();
  });

  test("a key within the 120 ms cancels the card", async () => {
    await show();
    move(40, at(3));
    await wait(60);
    fireEvent.keyDown(window, { key: "ArrowDown" });
    await wait(200);
    expect(card()).toBeNull();
  });

  test("a drag started within the 120 ms never shows the card", async () => {
    await show();
    move(40, at(3));
    await wait(20);
    fireEvent.pointerDown(scroller(), { button: 0, clientX: 40, clientY: at(3), pointerId: 1 });
    await wait(20);
    fireEvent.pointerMove(scroller(), { clientX: 50, clientY: at(3), pointerId: 1, buttons: 1 });
    expect(currentDrag()).not.toBeNull();
    // Any card mounted during the drag, even one hidden again in the same render pass.
    let mounted = 0;
    const watch = new MutationObserver((records) => {
      for (const r of records) for (const n of r.addedNodes) if (n instanceof HTMLElement && n.matches("[data-hover-card]")) mounted++;
    });
    watch.observe(document.body, { childList: true, subtree: true });
    for (let t = 0; t < 10; t++) {
      await wait(30);
      expect(card(), `at ${40 + 30 * (t + 1)} ms`).toBeNull();
    }
    await act(async () => {});
    watch.disconnect();
    expect(mounted).toBe(0);
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    expect(card()).toBeNull();
  });

  test("a card above the top of the view is kept inside the section", async () => {
    core.rowAt = (i) => (i === 0 ? { ...row(0), refs: many } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={onSelect} refs={() => refsOf("main")} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // Row 0 is partly scrolled out: its top is 10 px above the view's.
    scroller().scrollTop = 10;
    fireEvent.scroll(scroller());
    move(40, 5);
    await wait(120);
    expect(card()!.style.top).toBe("0px");
  });

  test("a new graph under the card hides it", async () => {
    await show();
    move(40, at(3));
    await wait(120);
    expect(card()).not.toBeNull();
    await replaceGraph(1);
    expect(card()).toBeNull();
  });
});

describe("hovering the branch column, when the graph is resized", () => {
  test("a resize hides a shown card and cancels a pending one", async () => {
    const watchers: (() => void)[] = [];
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(cb: () => void) {
          watchers.push(cb);
        }
        observe() {}
        disconnect() {}
      },
    );
    const refs: Refs_Serialize = { head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] };
    core.rowAt = (i) => (i === 3 ? { ...row(3), refs: [{ name: "2026-12-21-memegit-look-hover", kind: "Local" }] } : row(i));
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refs} refsWidth={160} />);
    await frame();
    await frame();
    await frame();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const scroller = screen.getByLabelText("Commit graph");
      const card = () => document.querySelector("[data-hover-card]");
      const resize = () => act(() => watchers.forEach((w) => w()));
      fireEvent.pointerMove(scroller, { clientX: 40, clientY: 3 * ROW_HEIGHT + 10, buttons: 0 });
      await act(() => vi.advanceTimersByTime(120));
      expect(card()).not.toBeNull();
      await resize();
      expect(card()).toBeNull();
      // Pending: a resize at 60 ms cancels it.
      fireEvent.pointerMove(scroller, { clientX: 400, clientY: 3 * ROW_HEIGHT + 10, buttons: 0 });
      fireEvent.pointerMove(scroller, { clientX: 40, clientY: 3 * ROW_HEIGHT + 10, buttons: 0 });
      await act(() => vi.advanceTimersByTime(60));
      await resize();
      await act(() => vi.advanceTimersByTime(200));
      expect(card()).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("right-clicking the graph", () => {
  const refsOf = (head: string): Refs_Serialize => ({ head: { Branch: head }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] });
  const labels: RefLabel[] = [
    { name: "HEAD", kind: "Head" },
    { name: "feature", kind: "Local" },
    { name: "main", kind: "Local" },
    { name: "origin/feature", kind: "Remote" },
    { name: "v1", kind: "Tag" },
  ];
  const scroller = () => screen.getByLabelText("Commit graph");
  const at = (index: number) => index * ROW_HEIGHT + 5;
  const commitOf = (i: number) => ({ oid: row(i).oid, summary: `summary ${i}`, isMerge: false });
  let onSelect: Mock;
  let onMenu: Mock;
  let onRefMenu: Mock;
  let onSwitch: Mock;

  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    onSelect = vi.fn();
    onMenu = vi.fn();
    onRefMenu = vi.fn();
    onSwitch = vi.fn();
  });
  afterEach(() => {
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
  });

  async function showGraph(refs: () => Refs_Serialize | null = () => refsOf("main"), refsWidth = 360, shown: RefLabel[] = labels) {
    recordCalls();
    core.rowAt = (i) => (i === 3 ? { ...row(3), refs: shown } : row(i));
    render(
      <GraphCanvas
        repoId={3}
        selectedOid={null}
        onSelect={onSelect}
        onMenu={onMenu}
        onRefMenu={onRefMenu}
        onSwitch={onSwitch}
        refs={refs}
        refsWidth={refsWidth}
      />,
    );
    await frame();
    await frame();
    await frame();
  }

  /** A right-click at (x, y) as WebKit sends it: the press, its mousedown, then `contextmenu`; true when the browser's menu was cancelled. */
  function rightClick(x: number, y: number, target: Element = scroller()) {
    fireEvent.pointerDown(target, { button: 2, buttons: 2, clientX: x, clientY: y, pointerId: 1 });
    fireEvent.mouseDown(target, { button: 2, buttons: 2, clientX: x, clientY: y });
    const shown = fireEvent.contextMenu(target, { button: 2, clientX: x, clientY: y });
    fireEvent.pointerUp(target, { button: 2, clientX: x, clientY: y, pointerId: 1 });
    return !shown;
  }

  test("a branch's or a tag's pill opens that reference's menu at the pointer, the current branch's ticked pill included", async () => {
    await showGraph();
    expect(textsOn(3).slice(0, 4)).toEqual(["✓ main", "feature", "origin/feature", "v1"]);
    const [main, feature, remote, tag] = pillsOn(3);
    expect(rightClick(feature.x + 2, at(3))).toBe(true);
    expect(onRefMenu).toHaveBeenLastCalledWith({ kind: "Local", name: "feature", oid: row(3).oid, isHead: false }, feature.x + 2, at(3));
    rightClick(main.x + 2, at(3));
    expect(onRefMenu).toHaveBeenLastCalledWith({ kind: "Local", name: "main", oid: row(3).oid, isHead: true }, main.x + 2, at(3));
    rightClick(remote.x + remote.w - 1, at(3));
    expect(onRefMenu).toHaveBeenLastCalledWith({ kind: "Remote", name: "origin/feature", oid: row(3).oid }, remote.x + remote.w - 1, at(3));
    rightClick(tag.x + 2, at(3));
    expect(onRefMenu).toHaveBeenLastCalledWith({ kind: "Tag", name: "v1", oid: row(3).oid }, tag.x + 2, at(3));
    expect(onRefMenu).toHaveBeenCalledTimes(4);
    expect(onMenu).not.toHaveBeenCalled();
  });

  test("another worktree's pill opens that worktree's menu; one no longer listed opens nothing", async () => {
    const linked = { path: "/r/app-feat", name: "app-feat", branch: null, head: row(3).oid, is_main: false, is_current: false, locked: true, missing: false };
    let listed = true;
    await showGraph(() => ({ ...refsOf("main"), worktrees: listed ? [linked] : [] }), 360, [{ name: "/r/app-feat", kind: "Worktree" }]);
    const [pill] = pillsOn(3);
    rightClick(pill.x + 2, at(3));
    expect(onRefMenu).toHaveBeenLastCalledWith(
      { kind: "Worktree", path: "/r/app-feat", name: "app-feat", branch: null, isMain: false, isCurrent: false, locked: true, missing: false },
      pill.x + 2,
      at(3),
    );
    listed = false;
    rightClick(pill.x + 2, at(3));
    expect(onRefMenu).toHaveBeenCalledTimes(1);
  });

  test("beside the pills, the row's message and a row with no labels open the commit's menu at the pointer", async () => {
    await showGraph();
    const [, , , tag] = pillsOn(3);
    rightClick(tag.x + tag.w + 2, at(3));
    expect(onMenu).toHaveBeenLastCalledWith(commitOf(3), tag.x + tag.w + 2, at(3));
    rightClick(500, at(3));
    expect(onMenu).toHaveBeenLastCalledWith(commitOf(3), 500, at(3));
    rightClick(20, at(2));
    expect(onMenu).toHaveBeenLastCalledWith(commitOf(2), 20, at(2));
    expect(onMenu).toHaveBeenCalledTimes(3);
    expect(onRefMenu).not.toHaveBeenCalled();
  });

  test("HEAD's pill, the count, a ghost's pill, the scrollbar's column, a row not loaded and below the last row open nothing", async () => {
    await showGraph(() => ({ ...refsOf("main"), head: { Detached: row(3).oid } }), 160);
    expect(textsOn(3).slice(0, 3)).toEqual(["HEAD", "feature", "+3"]);
    const [head] = pillsOn(3);
    const plus = calls.find((c) => c.name === "fillText" && c.args[0] === "+3")!;
    rightClick(head.x + 2, at(3));
    rightClick((plus.args[1] as number) + 2, at(3));
    rightClick(800 - 16, at(3));
    await ghost({ Moves: { to: row(3).oid, leaves: 0, joins: 0 } });
    const [ghostPill] = pillsOn(3);
    rightClick(ghostPill.x + 2, at(3));
    showGhost(3, null);
    expect(onMenu).not.toHaveBeenCalled();
    expect(onRefMenu).not.toHaveBeenCalled();
    cleanup();
    commands.graphLen.mockResolvedValue(len({ known: 5 }));
    await showGraph();
    rightClick(400, at(6));
    cleanup();
    commands.graphLen.mockResolvedValue(len());
    await showGraph();
    scroller().scrollTop = 50_000 * ROW_HEIGHT;
    rightClick(400, at(10));
    expect(onMenu).not.toHaveBeenCalled();
    expect(onRefMenu).not.toHaveBeenCalled();
  });

  test("a right-click selects nothing, starts no drag and moves no focus", async () => {
    await showGraph();
    const [, feature] = pillsOn(3);
    const before = document.activeElement;
    // Held and moved past the drag's threshold.
    fireEvent.pointerDown(scroller(), { button: 2, buttons: 2, clientX: feature.x + 2, clientY: at(3), pointerId: 1 });
    fireEvent.pointerMove(scroller(), { clientX: feature.x + 20, clientY: at(3), pointerId: 1, buttons: 2 });
    expect(currentDrag()).toBeNull();
    fireEvent.contextMenu(scroller(), { button: 2, clientX: feature.x + 20, clientY: at(3) });
    fireEvent.pointerUp(scroller(), { button: 2, pointerId: 1 });
    expect(onSelect).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(before);
    // A Control-press (macOS's right-click) moved as far: no drag either.
    fireEvent.pointerDown(scroller(), { button: 0, buttons: 1, ctrlKey: true, clientX: 400, clientY: at(4), pointerId: 1 });
    fireEvent.pointerMove(scroller(), { clientX: 420, clientY: at(4), pointerId: 1, buttons: 1 });
    expect(currentDrag()).toBeNull();
    fireEvent.pointerUp(scroller(), { pointerId: 1 });
    expect(document.activeElement).toBe(before);
  });

  test("a right-click starts no double-click series: a double-click after it still switches", async () => {
    await showGraph();
    const [, feature] = pillsOn(3);
    rightClick(feature.x + 2, at(3));
    for (let i = 0; i < 2; i++) {
      fireEvent.pointerDown(scroller(), { button: 0, clientX: feature.x + 2, clientY: at(3), pointerId: 1 });
      fireEvent.pointerUp(scroller(), { button: 0, clientX: feature.x + 2, clientY: at(3), pointerId: 1 });
      fireEvent.click(scroller(), { clientX: feature.x + 2, clientY: at(3), detail: i + 1 });
    }
    fireEvent.doubleClick(scroller(), { clientX: feature.x + 2, clientY: at(3), detail: 2 });
    expect(onSwitch).toHaveBeenCalledWith({ kind: "Local", name: "feature", oid: row(3).oid, isHead: false });
  });
});

describe("a run of commits", () => {
  const refsOf = (head: string): Refs_Serialize => ({ head: { Branch: head }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] });
  const at = (index: number) => index * ROW_HEIGHT + 5;
  const oids = (...indexes: number[]) => indexes.map((i) => row(i).oid);
  const scroller = () => screen.getByLabelText("Commit graph");
  let onSelect: Mock<(oid: string | null) => void>;
  let onRun: Mock<(run: Run | null) => void>;
  let onMenu: Mock;
  let onRunMenu: Mock;
  /** What the owner holds, as last rendered. */
  let held: { selected: string | null; run: Run | null };

  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    document.documentElement.style.setProperty("--mg-selection", "#sel");
    onSelect = vi.fn();
    onRun = vi.fn();
    onMenu = vi.fn();
    onRunMenu = vi.fn();
    held = { selected: null, run: null };
  });
  afterEach(() => {
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    document.documentElement.style.removeProperty("--mg-selection");
  });

  /** The workspace's part: the selection and the run in state; a new selection drops a run it does not anchor. */
  function Owner({ initial, ...props }: { initial: string | null } & Partial<ComponentProps<typeof GraphCanvas>>) {
    const [selected, setSelected] = useState(initial);
    const [run, setRun] = useState<Run | null>(null);
    held = { selected, run };
    return (
      <GraphCanvas
        repoId={3}
        selectedOid={selected}
        onSelect={(oid) => {
          onSelect(oid);
          setSelected(oid);
          setRun((r) => (r && r.anchor !== oid ? null : r));
        }}
        run={run}
        onRun={(r) => {
          onRun(r);
          setRun(r);
        }}
        onMenu={onMenu}
        onRunMenu={onRunMenu}
        {...props}
      />
    );
  }
  async function show(initial: string | null = row(2).oid, props: Partial<ComponentProps<typeof GraphCanvas>> = {}) {
    recordCalls();
    render(<Owner initial={initial} {...props} />);
    await frame();
    await frame();
    await frame();
  }
  /** Lets the core's answers land, then draws a frame. */
  async function settle() {
    await act(async () => {});
    await frame();
  }
  /** The rows filled in the selection's colour in the last frame. */
  const filled = () => calls.filter((c) => c.name === "fillRect" && c.fill === "#sel").map((c) => (c.args[1] as number) / ROW_HEIGHT);
  async function shiftClick(index: number) {
    fireEvent.click(scroller(), { clientX: 400, clientY: at(index), shiftKey: true });
    await settle();
  }
  const pressAt = (index: number, x = 400) => fireEvent.pointerDown(scroller(), { button: 0, clientX: x, clientY: at(index), pointerId: 1 });
  const moveTo = (y: number, x = 410) => fireEvent.pointerMove(scroller(), { clientX: x, clientY: y, pointerId: 1, buttons: 1 });
  const release = (y: number) => fireEvent.pointerUp(scroller(), { clientX: 410, clientY: y, pointerId: 1 });
  /** `graph_run` answers when told, with the generation given. */
  function holdAnswers() {
    const answers: ((generation?: number) => void)[] = [];
    commands.graphRun.mockImplementation(
      (_id: number, anchor: string, to: RunTo) =>
        new Promise((resolve) => answers.push((generation = core.generation) => resolve({ generation, ...(core.runFor ?? lineRun)(anchor, to), complete: core.complete ?? true }))),
    );
    return answers;
  }

  test("Shift+click asks the core from the anchor to that row and paints every commit of the answer", async () => {
    // Row 4 is on another line.
    core.runFor = () => ({ commits: [2, 3, 5].map(runCommit), capped: false });
    await show();
    expect(filled()).toEqual([2]);
    await shiftClick(5);
    expect(commands.graphRun).toHaveBeenCalledWith(3, row(2).oid, { Row: row(5).oid });
    expect(onRun).toHaveBeenCalledTimes(1);
    expect(idsOf(onRun.mock.calls[0][0]!)).toEqual(oids(2, 3, 5));
    expect(held.selected).toBe(row(2).oid);
    expect(held.run?.anchor).toBe(row(2).oid);
    expect(filled()).toEqual([2, 3, 5]);
  });

  test("a plain click, an arrow key and Escape go back to one commit", async () => {
    await show();
    await shiftClick(4);
    expect(held.run).not.toBeNull();
    fireEvent.click(scroller(), { clientY: at(7) });
    await settle();
    expect(held).toEqual({ selected: row(7).oid, run: null });
    expect(filled()).toEqual([7]);
    // A click on the anchor itself.
    await shiftClick(9);
    fireEvent.click(scroller(), { clientY: at(7) });
    await settle();
    expect(held).toEqual({ selected: row(7).oid, run: null });
    await shiftClick(9);
    expect(held.run?.commits).toHaveLength(3);
    fireEvent.keyDown(scroller(), { key: "ArrowDown" });
    await settle();
    expect(held).toEqual({ selected: row(8).oid, run: null });
    await shiftClick(10);
    expect(fireEvent.keyDown(scroller(), { key: "Escape" })).toBe(false);
    await settle();
    expect(held).toEqual({ selected: row(8).oid, run: null });
    expect(filled()).toEqual([8]);
    // With no run, Escape is not the graph's.
    expect(fireEvent.keyDown(scroller(), { key: "Escape" })).toBe(true);
  });

  test("a press on an unselected row moved 10 px selects that row and extends to the row under the pointer", async () => {
    await show();
    pressAt(6);
    moveTo(at(6));
    expect(onSelect.mock.calls).toEqual([[row(6).oid]]);
    expect(currentDrag()).toBeNull();
    expect(commands.graphRun).not.toHaveBeenCalled();
    moveTo(at(9));
    await settle();
    expect(commands.graphRun).toHaveBeenCalledWith(3, row(6).oid, { Row: row(9).oid });
    expect(idsOf(held.run!)).toEqual(oids(6, 7, 8, 9));
    expect(filled()).toEqual([6, 7, 8, 9]);
    // Back up past the anchor: the run goes the other way.
    moveTo(at(4));
    await settle();
    expect(idsOf(held.run!)).toEqual(oids(4, 5, 6));
    release(at(4));
    // The click after it selects no single row.
    fireEvent.click(scroller(), { clientY: at(4) });
    await settle();
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(held.selected).toBe(row(6).oid);
    expect(idsOf(held.run!)).toEqual(oids(4, 5, 6));
  });

  test("while the pointer keeps to one row the core is asked once", async () => {
    await show();
    pressAt(6);
    moveTo(at(6));
    moveTo(at(9));
    moveTo(at(9) + 10);
    moveTo(at(9) + 10, 600);
    await settle();
    moveTo(at(9) + 20, 300);
    await settle();
    expect(commands.graphRun).toHaveBeenCalledTimes(1);
    release(at(9));
  });

  test("a second ask waits for the first, and only the last waiting one is sent", async () => {
    const answers = holdAnswers();
    await show();
    pressAt(6);
    moveTo(at(6));
    moveTo(at(8));
    moveTo(at(9));
    moveTo(at(10));
    const asked = () => commands.graphRun.mock.calls.map(([, , to]) => to);
    expect(asked()).toEqual([{ Row: row(8).oid }]);
    await act(async () => answers.shift()!());
    expect(asked()).toEqual([{ Row: row(8).oid }, { Row: row(10).oid }]);
    await act(async () => answers.shift()!());
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(6, 7, 8, 9, 10));
    release(at(10));
  });

  test("a sweep ended by Escape leaves the anchor alone selected, even when an answer lands after it", async () => {
    const answers = holdAnswers();
    await show();
    pressAt(6);
    moveTo(at(6));
    moveTo(at(9));
    fireEvent.keyDown(window, { key: "Escape" });
    await act(async () => answers.shift()!());
    await frame();
    expect(held).toEqual({ selected: row(6).oid, run: null });
    expect(filled()).toEqual([6]);
    release(at(9));
    fireEvent.click(scroller(), { clientY: at(9) });
    expect(onSelect.mock.calls).toEqual([[row(6).oid]]);
  });

  test("a press on the selected row moved 10 px drags the commit, as before", async () => {
    await show(row(3).oid);
    pressAt(3);
    moveTo(at(3));
    expect(currentDrag()?.source).toEqual({ kind: "Commit", commit: { oid: row(3).oid, summary: "summary 3", isMerge: false } });
    expect(onSelect).not.toHaveBeenCalled();
    release(at(3));
  });

  test("a press on a row of the run drags the run", async () => {
    await show();
    await shiftClick(4);
    pressAt(3);
    moveTo(at(3));
    const source = currentDrag()?.source;
    expect(source?.kind).toBe("Run");
    expect(source?.kind === "Run" && idsOf(source.run)).toEqual(oids(2, 3, 4));
    expect(currentDrag()?.name).toBe("3 commits");
    expect(onSelect).not.toHaveBeenCalled();
    release(at(3));
  });

  test("a press on a branch's pill of an unselected row drags the branch", async () => {
    core.rowAt = (i) => (i === 5 ? { ...row(5), refs: [{ name: "feature", kind: "Local" }] } : row(i));
    await show(row(2).oid, { refs: () => refsOf("main"), refsWidth: 160 });
    const [feature] = pillsOn(5);
    pressAt(5, feature.x + 2);
    moveTo(at(5), feature.x + 12);
    expect(currentDrag()?.source).toEqual({ kind: "Ref", target: { kind: "Local", name: "feature", oid: row(5).oid, isHead: false } });
    expect(onSelect).not.toHaveBeenCalled();
    release(at(5));
  });

  test("near the bottom edge a sweep scrolls the graph and asks for the new row; the scrolling stops with the sweep", async () => {
    await show(null);
    pressAt(15);
    // Row 21, 5 px from the bottom edge: 6 px a frame.
    moveTo(VIEWPORT - 5);
    await settle();
    expect(commands.graphRun).toHaveBeenCalledWith(3, row(15).oid, { Row: row(21).oid });
    for (let i = 0; i < 4; i++) await frame();
    await settle();
    expect(scroller().scrollTop).toBeGreaterThanOrEqual(24);
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(15).oid, { Row: row(22).oid });
    release(VIEWPORT - 5);
    const top = scroller().scrollTop;
    await frame();
    await frame();
    expect(scroller().scrollTop).toBe(top);
  });

  test("Shift+Down extends by one older commit, Shift+Up toward the anchor shortens without asking", async () => {
    await show(row(5).oid);
    const key = async (k: string) => {
      fireEvent.keyDown(scroller(), { key: k, shiftKey: true });
      await settle();
    };
    await key("ArrowDown");
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(5).oid, { Older: row(5).oid });
    expect(idsOf(held.run!)).toEqual(oids(5, 6));
    await key("ArrowDown");
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(5).oid, { Older: row(6).oid });
    expect(idsOf(held.run!)).toEqual(oids(5, 6, 7));
    commands.graphRun.mockClear();
    await key("ArrowUp");
    expect(idsOf(held.run!)).toEqual(oids(5, 6));
    await key("ArrowUp");
    expect(held).toEqual({ selected: row(5).oid, run: null });
    expect(commands.graphRun).not.toHaveBeenCalled();
    expect(filled()).toEqual([5]);
    // Above the anchor: the mirror.
    await key("ArrowUp");
    expect(commands.graphRun).toHaveBeenCalledWith(3, row(5).oid, { Newer: row(5).oid });
    expect(idsOf(held.run!)).toEqual(oids(4, 5));
    commands.graphRun.mockClear();
    await key("ArrowDown");
    expect(held).toEqual({ selected: row(5).oid, run: null });
    expect(commands.graphRun).not.toHaveBeenCalled();
  });

  test("the far end is scrolled into view", async () => {
    await show(row(19).oid);
    expect(scroller().scrollTop).toBe(0);
    fireEvent.keyDown(scroller(), { key: "ArrowDown", shiftKey: true });
    await settle();
    fireEvent.keyDown(scroller(), { key: "ArrowDown", shiftKey: true });
    await settle();
    expect(idsOf(held.run!)).toEqual(oids(19, 20, 21));
    expect(scroller().scrollTop).toBe(22 * ROW_HEIGHT - VIEWPORT);
  });

  test('the live region says "3 commits selected", and the capped sentence when capped', async () => {
    await show();
    await shiftClick(4);
    expect(liveText()).toBe("3 commits selected");
    core.runFor = (anchor, to) => ({ ...lineRun(anchor, to), capped: true });
    await shiftClick(6);
    expect(liveText()).toBe("5 commits selected. A selection holds at most 200 commits.");
  });

  test("a new generation asks again: the same commits keep the run, others leave the anchor", async () => {
    await show();
    await shiftClick(4);
    commands.graphRun.mockClear();
    // The same commits, each a row lower.
    core.generation = 1;
    core.rowAt = (i) => row(i - 1);
    core.indexOf = (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! + 1);
    await replaceGraph(1);
    await settle();
    await frame();
    expect(commands.graphRun).toHaveBeenCalledWith(3, row(2).oid, { Row: row(4).oid });
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(held.run!.commits.map((c) => c.row)).toEqual([3, 4, 5]);
    expect(filled()).toEqual([3, 4, 5]);
    // A graph in which they are not that run any more.
    core.generation = 2;
    core.runFor = (anchor) => ({ commits: [runCommit(core.indexOf(anchor)!), runCommit(core.indexOf(anchor)! + 1)], capped: false });
    await replaceGraph(2);
    await settle();
    await frame();
    expect(held).toEqual({ selected: row(2).oid, run: null });
    expect(filled()).toEqual([3]);
  });

  /**
   * The graph replaced by one whose walk has reached row `walked` only, each commit a row
   * lower; `graph_run` answers as the core does: no commits when the anchor has no row yet, the
   * anchor alone when the target has none.
   */
  async function replaceWalking(walked: { rows: number }, known: number, complete: boolean, generation = 1) {
    core.generation = generation;
    core.complete = complete;
    core.rowAt = (i) => row(i - 1);
    core.indexOf = (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! + 1);
    core.runFor = (anchor, to) => {
      const a = core.indexOf(anchor);
      if (a === null || a >= walked.rows) return { commits: [], capped: false };
      const t = core.indexOf(to.Row!);
      if (t === null || t >= walked.rows) return { commits: [runCommit(a)], capped: false };
      return lineRun(anchor, to);
    };
    await replaceGraph(generation, known, complete);
    await settle();
    await frame();
  }

  test("a graph read again whose walk has not reached the far end keeps the run; complete with the same commits, it keeps it with the new rows", async () => {
    await show();
    await shiftClick(4);
    onRun.mockClear();
    // The far end (row 4, row 5 now) is not walked yet; the anchor and the commit after it are.
    const walked = { rows: 5 };
    await replaceWalking(walked, 5, false);
    expect(onRun).not.toHaveBeenCalled();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    // The new graph's rows walked so far are drawn: the run's two among them stay filled.
    expect(filled()).toEqual([3, 4]);
    walked.rows = 100_000;
    core.complete = true;
    await replaceGraph(1, 100_000, true);
    await settle();
    await frame();
    expect(onRun).toHaveBeenCalledTimes(1);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(held.run!.commits.map((c) => c.row)).toEqual([3, 4, 5]);
    expect(filled()).toEqual([3, 4, 5]);
  });

  test("a renew held while the walk ran is decided once it is complete, with no further length change: other commits leave the anchor", async () => {
    await show();
    await shiftClick(4);
    onRun.mockClear();
    const walked = { rows: 5 };
    await replaceWalking(walked, 5, false);
    expect(held.run).not.toBeNull();
    // Complete at the same length: the far end is not in this graph.
    core.complete = true;
    await replaceGraph(1, 5, true);
    await settle();
    await frame();
    expect(onRun.mock.calls).toEqual([[null]]);
    expect(held).toEqual({ selected: row(2).oid, run: null });
  });

  test("while the rows of the run are of an older graph, the run's menu by keyboard is placed at the anchor's row, not at an old row number", async () => {
    await show(row(2).oid, { refsWidth: 200 });
    await shiftClick(4);
    await replaceWalking({ rows: 5 }, 5, false);
    fireEvent.keyDown(scroller(), { key: "ContextMenu" });
    // The anchor is at row 3 in this graph; the far end's old row number (4) is not used.
    expect(onRunMenu).toHaveBeenCalledWith(held.run, 200 + 48, 4 * ROW_HEIGHT);
  });

  test("two quick Shift+Down extend by two; a Shift+Up pressed while an extension is on its way acts on the run it brings", async () => {
    const answers = holdAnswers();
    await show(row(5).oid);
    const key = (k: string) => fireEvent.keyDown(scroller(), { key: k, shiftKey: true });
    key("ArrowDown");
    key("ArrowDown");
    await act(async () => answers.shift()!());
    await act(async () => answers.shift()!());
    await frame();
    expect(commands.graphRun.mock.calls.map(([, , to]) => to)).toEqual([{ Older: row(5).oid }, { Older: row(6).oid }]);
    expect(idsOf(held.run!)).toEqual(oids(5, 6, 7));
    key("ArrowDown");
    key("ArrowUp");
    await act(async () => answers.shift()!());
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(5, 6, 7));
    expect(commands.graphRun).toHaveBeenCalledTimes(3);
  });

  test("after a failed read of a newer graph's length, a person's ask is still sent", async () => {
    const answers = holdAnswers();
    await show();
    fireEvent.click(scroller(), { clientX: 400, clientY: at(4), shiftKey: true });
    commands.graphLen.mockRejectedValue(new Error("gone"));
    await act(async () => answers.shift()!(1));
    await frame();
    expect(commands.graphRun).toHaveBeenCalledTimes(1);
    fireEvent.click(scroller(), { clientX: 400, clientY: at(6), shiftKey: true });
    await act(async () => {});
    expect(commands.graphRun).toHaveBeenCalledTimes(2);
  });

  test("with the pointer past an edge the graph cannot scroll beyond, a sweep's frames draw nothing and ask nothing", async () => {
    await show(null);
    // The graph at its top: a scroll above it stays at 0.
    let top = 0;
    Object.defineProperty(scroller(), "scrollTop", { configurable: true, get: () => top, set: (v: number) => (top = Math.max(0, v)) });
    pressAt(1);
    moveTo(-20);
    await settle();
    const asked = commands.graphRun.mock.calls.length;
    await frame();
    await frame();
    // Only the sweep's own frame is waiting: no draw was asked for.
    expect(frames).toHaveLength(1);
    expect(commands.graphRun).toHaveBeenCalledTimes(asked);
    release(-20);
  });

  test("a renew sent on a complete graph, answered empty by a newer graph still walking that the view already has, keeps the run; complete, the same commits renew it", async () => {
    await show();
    await shiftClick(4);
    const answers = holdAnswers();
    onRun.mockClear();
    // Generation 1, complete, the same rows: the renew goes out and is held by the core.
    core.generation = 1;
    await replaceGraph(1);
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(2).oid, { Row: row(4).oid });
    // The core moves to generation 2 before answering; the view has it first.
    const walked = { rows: 2 };
    await replaceWalking(walked, 2, false, 2);
    // The answer: generation 2, empty (the anchor not walked yet), not complete.
    await act(async () => answers.shift()!());
    await frame();
    expect(onRun).not.toHaveBeenCalled();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    // The walk ends: asked again, the same commits keep the run with this graph's rows.
    walked.rows = 100_000;
    core.complete = true;
    await replaceGraph(2, 100_000, true);
    await act(async () => answers.shift()!());
    await frame();
    expect(onRun).toHaveBeenCalledTimes(1);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(held.run!.commits.map((c) => c.row)).toEqual([3, 4, 5]);
  });

  test("a Shift+click answered by a walk not yet complete with one commit keeps the run held; asked again as the walk goes on, the run then answered is taken", async () => {
    await show();
    // A graph still being walked, every row of interest already walked.
    core.generation = 1;
    core.complete = false;
    await replaceGraph(1, 50, false);
    await settle();
    await shiftClick(4);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    onRun.mockClear();
    core.runFor = (anchor) => ({ commits: [runCommit(core.indexOf(anchor)!)], capped: false });
    await shiftClick(7);
    expect(onRun).not.toHaveBeenCalled();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    const asked = commands.graphRun.mock.calls.length;
    core.runFor = undefined;
    core.complete = true;
    await replaceGraph(1, 100_000, true);
    await settle();
    expect(commands.graphRun).toHaveBeenCalledTimes(asked + 1);
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(2).oid, { Row: row(7).oid });
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5, 6, 7));
  });

  test("a sweep's move answered empty by a walk not yet complete drops nothing, and is asked again as the walk goes on", async () => {
    await show();
    core.generation = 1;
    core.complete = false;
    await replaceGraph(1, 50, false);
    await settle();
    pressAt(6);
    moveTo(at(6));
    moveTo(at(8));
    await settle();
    expect(idsOf(held.run!)).toEqual(oids(6, 7, 8));
    core.runFor = () => ({ commits: [], capped: false });
    moveTo(at(9));
    await settle();
    expect(idsOf(held.run!)).toEqual(oids(6, 7, 8));
    core.runFor = undefined;
    await replaceGraph(1, 60, false);
    await settle();
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(6).oid, { Row: row(9).oid });
    expect(idsOf(held.run!)).toEqual(oids(6, 7, 8, 9));
    release(at(9));
  });

  test("a shorten step while a renew is on its way, on a complete graph: the renew is asked again from the new far end and the rows are renewed", async () => {
    await show();
    await shiftClick(5);
    const answers = holdAnswers();
    core.generation = 1;
    core.rowAt = (i) => row(i - 1);
    core.indexOf = (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! + 1);
    await replaceGraph(1);
    fireEvent.keyDown(scroller(), { key: "ArrowUp", shiftKey: true });
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    // The renew from before the step is not taken; the one after it is sent and taken.
    await act(async () => answers.shift()!());
    expect(commands.graphRun.mock.calls.slice(-2).map(([, , to]) => to)).toEqual([{ Row: row(5).oid }, { Row: row(4).oid }]);
    await act(async () => answers.shift()!());
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(held.run!.commits.map((c) => c.row)).toEqual([3, 4, 5]);
  });

  test("a failed renew on a complete graph is asked again once; a second failure asks nothing more", async () => {
    await show();
    await shiftClick(4);
    const before = commands.graphRun.mock.calls.length;
    commands.graphRun.mockRejectedValue(new Error("busy"));
    core.generation = 1;
    await replaceGraph(1);
    await settle();
    await settle();
    await settle();
    expect(commands.graphRun).toHaveBeenCalledTimes(before + 2);
    expect(held.run).not.toBeNull();
  });

  test("a failed renew asked again once is taken when that one answers", async () => {
    await show();
    await shiftClick(4);
    commands.graphRun.mockRejectedValueOnce(new Error("busy"));
    core.generation = 1;
    core.rowAt = (i) => row(i - 1);
    core.indexOf = (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! + 1);
    await replaceGraph(1);
    await settle();
    await settle();
    expect(held.run!.commits.map((c) => c.row)).toEqual([3, 4, 5]);
  });

  test("an older ask answered empty by a walk not yet complete while a newer one waits is not asked again: the newer one's run stays", async () => {
    await show();
    core.generation = 1;
    core.complete = false;
    await replaceGraph(1, 50, false);
    await settle();
    const answers = holdAnswers();
    onRun.mockClear();
    await shiftClick(9);
    await shiftClick(11);
    core.runFor = () => ({ commits: [], capped: false });
    await act(async () => answers.shift()!());
    core.runFor = undefined;
    await act(async () => answers.shift()!());
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5, 6, 7, 8, 9, 10, 11));
    await replaceGraph(1, 60, false);
    await settle();
    const toNine = commands.graphRun.mock.calls.filter(([, , to]) => JSON.stringify(to) === JSON.stringify({ Row: row(9).oid }));
    expect(toNine).toHaveLength(1);
    expect(answers).toHaveLength(0);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5, 6, 7, 8, 9, 10, 11));
    expect(onRun).toHaveBeenCalledTimes(1);
  });

  test("a renew answered empty by a walk not yet complete while a Shift+click waits is replaced for good by the Shift+click", async () => {
    await show();
    await shiftClick(4);
    const answers = holdAnswers();
    core.generation = 1;
    core.complete = false;
    await replaceGraph(1, 50, false);
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(2).oid, { Row: row(4).oid });
    onRun.mockClear();
    await shiftClick(7);
    core.runFor = () => ({ commits: [], capped: false });
    await act(async () => answers.shift()!());
    core.runFor = undefined;
    await act(async () => answers.shift()!());
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5, 6, 7));
    const asked = commands.graphRun.mock.calls.length;
    await replaceGraph(1, 60, false);
    await settle();
    core.complete = true;
    await replaceGraph(1, 100_000, true);
    await settle();
    expect(commands.graphRun).toHaveBeenCalledTimes(asked);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5, 6, 7));
    expect(onRun).not.toHaveBeenCalledWith(null);
  });

  test("a shorten step with an ask undecided: the undecided ask is not sent on the next progress event", async () => {
    await show();
    core.generation = 1;
    core.complete = false;
    await replaceGraph(1, 50, false);
    await settle();
    await shiftClick(5);
    core.runFor = () => ({ commits: [], capped: false });
    await shiftClick(7);
    core.runFor = undefined;
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5));
    fireEvent.keyDown(scroller(), { key: "ArrowUp", shiftKey: true });
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    const asked = commands.graphRun.mock.calls.length;
    await replaceGraph(1, 60, false);
    await settle();
    expect(commands.graphRun).toHaveBeenCalledTimes(asked);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
  });

  test("a person's extend that fails on a complete graph while the run is being renewed asks for the renew again, once", async () => {
    await show();
    await shiftClick(4);
    const answers = holdAnswers();
    core.generation = 1;
    core.rowAt = (i) => row(i - 1);
    core.indexOf = (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! + 1);
    await replaceGraph(1);
    await shiftClick(6);
    // The renew is replaced by the Shift+click, which fails.
    commands.graphRun.mockRejectedValueOnce(new Error("busy"));
    await act(async () => answers.shift()!());
    await settle();
    expect(commands.graphRun).toHaveBeenLastCalledWith(3, row(2).oid, { Row: row(4).oid });
    const asked = commands.graphRun.mock.calls.length;
    await act(async () => answers.shift()!());
    await settle();
    expect(commands.graphRun).toHaveBeenCalledTimes(asked);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(held.run!.commits.map((c) => c.row)).toEqual([3, 4, 5]);
  });

  test("an answer of an old generation is dropped, and asked again in the new one", async () => {
    const answers = holdAnswers();
    await show();
    fireEvent.click(scroller(), { clientX: 400, clientY: at(4), shiftKey: true });
    core.generation = 1;
    await replaceGraph(1);
    await act(async () => answers.shift()!(0));
    await frame();
    expect(onRun).not.toHaveBeenCalled();
    expect(commands.graphRun).toHaveBeenCalledTimes(2);
    await act(async () => answers.shift()!(1));
    await frame();
    expect(onRun).toHaveBeenCalledTimes(1);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
  });

  test("an answer of a newer generation waits for that graph, then is asked again", async () => {
    const answers = holdAnswers();
    await show();
    fireEvent.click(scroller(), { clientX: 400, clientY: at(4), shiftKey: true });
    core.generation = 1;
    commands.graphLen.mockResolvedValue(len({ generation: 1 }));
    await act(async () => answers.shift()!(1));
    await frame();
    expect(onRun).not.toHaveBeenCalled();
    // The view read the new graph's length and asked again in it.
    expect(commands.graphRun).toHaveBeenCalledTimes(2);
    await act(async () => answers.shift()!(1));
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
  });

  test("an old Shift+Down answer does not replay the steps pressed after it over a newer Shift+click: the click's run stands", async () => {
    const answers = holdAnswers();
    await show(row(5).oid);
    const key = () => fireEvent.keyDown(scroller(), { key: "ArrowDown", shiftKey: true });
    key();
    key();
    fireEvent.click(scroller(), { clientX: 400, clientY: at(9), shiftKey: true });
    await act(async () => answers.shift()!());
    await act(async () => answers.shift()?.());
    await frame();
    expect(commands.graphRun.mock.calls.map(([, , to]) => to)).toEqual([{ Older: row(5).oid }, { Row: row(9).oid }]);
    expect(idsOf(held.run!)).toEqual(oids(5, 6, 7, 8, 9));
  });

  test("an older ask answered with no run by a complete walk while a newer one waits leaves the held run held and tells the owner nothing", async () => {
    await show();
    await shiftClick(4);
    const answers = holdAnswers();
    onRun.mockClear();
    fireEvent.click(scroller(), { clientX: 400, clientY: at(6), shiftKey: true });
    fireEvent.click(scroller(), { clientX: 400, clientY: at(8), shiftKey: true });
    core.runFor = () => ({ commits: [], capped: false });
    await act(async () => answers.shift()!());
    core.runFor = undefined;
    await frame();
    expect(onRun).not.toHaveBeenCalled();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(liveText()).toBe("3 commits selected");
    await act(async () => answers.shift()!());
    await frame();
    expect(onRun).toHaveBeenCalledTimes(1);
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4, 5, 6, 7, 8));
  });

  test("after a new generation keeps the run, the live region says `3 commits selected`", async () => {
    await show();
    await shiftClick(4);
    core.generation = 1;
    core.rowAt = (i) => row(i - 1);
    core.indexOf = (oid) => (plainIndex(oid) === null ? null : plainIndex(oid)! + 1);
    await replaceGraph(1);
    await settle();
    await frame();
    expect(idsOf(held.run!)).toEqual(oids(2, 3, 4));
    expect(liveText()).toBe("3 commits selected");
  });

  test("an ask on its way for A, then the owner selects B and A again: its answer is not taken", async () => {
    const answers = holdAnswers();
    recordCalls();
    const { rerender } = render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} onRun={onRun} />);
    await frame();
    await frame();
    await frame();
    fireEvent.click(scroller(), { clientX: 400, clientY: at(4), shiftKey: true });
    expect(commands.graphRun).toHaveBeenCalledTimes(1);
    rerender(<GraphCanvas repoId={3} selectedOid={row(7).oid} onSelect={onSelect} onRun={onRun} />);
    rerender(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} onRun={onRun} />);
    await act(async () => answers.shift()!());
    await frame();
    expect(onRun).not.toHaveBeenCalled();
    expect(filled()).toEqual([2]);
  });

  test("a shorten step while the run's rows are of an older graph scrolls nothing", async () => {
    await show();
    await shiftClick(40);
    expect(idsOf(held.run!)).toHaveLength(39);
    expect(scroller().scrollTop).toBe(0);
    // The graph read again, its walk not yet at the far end: the run is held by its ids, its rows of the graph before.
    await replaceWalking({ rows: 5 }, 5, false);
    expect(idsOf(held.run!)).toHaveLength(39);
    fireEvent.keyDown(scroller(), { key: "ArrowUp", shiftKey: true });
    await settle();
    expect(idsOf(held.run!)).toHaveLength(38);
    expect(scroller().scrollTop).toBe(0);
  });

  test("a right click on a row of the run asks for the run's menu; on a row outside it selects that row and asks for its menu; with no run it selects nothing", async () => {
    await show();
    fireEvent.contextMenu(scroller(), { clientX: 400, clientY: at(8) });
    expect(onMenu).toHaveBeenCalledWith({ oid: row(8).oid, summary: "summary 8", isMerge: false }, 400, at(8));
    expect(onSelect).not.toHaveBeenCalled();
    onMenu.mockClear();
    await shiftClick(4);
    expect(fireEvent.contextMenu(scroller(), { clientX: 400, clientY: at(3) })).toBe(false);
    expect(onRunMenu).toHaveBeenCalledWith(held.run, 400, at(3));
    expect(onMenu).not.toHaveBeenCalled();
    fireEvent.contextMenu(scroller(), { clientX: 400, clientY: at(8) });
    await settle();
    expect(onSelect).toHaveBeenLastCalledWith(row(8).oid);
    expect(held).toEqual({ selected: row(8).oid, run: null });
    expect(onMenu).toHaveBeenCalledWith({ oid: row(8).oid, summary: "summary 8", isMerge: false }, 400, at(8));
    expect(onRunMenu).toHaveBeenCalledTimes(1);
  });

  test("the context-menu key with a run asks for the run's menu, below its far end", async () => {
    await show(row(2).oid, { refsWidth: 200 });
    await shiftClick(4);
    fireEvent.keyDown(scroller(), { key: "ContextMenu" });
    expect(onRunMenu).toHaveBeenCalledWith(held.run, 200 + 48, 5 * ROW_HEIGHT);
    fireEvent.keyDown(scroller(), { key: "F10", shiftKey: true });
    expect(onRunMenu).toHaveBeenCalledTimes(2);
    expect(onMenu).not.toHaveBeenCalled();
  });
});

test("the selected commit's summary is announced with hidden characters and line breaks as code points", async () => {
  core.rowAt = (i) => (i === 5 ? { ...row(5), summary: "Fi\u202Ex\u200B\nit" } : row(i));
  render(<GraphCanvas repoId={3} selectedOid={row(5).oid} onSelect={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(liveText()).toBe("Fi[U+202E]x[U+200B][U+000A]it");
});

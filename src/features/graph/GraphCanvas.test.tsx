import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { GraphProgress, GraphRow } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphSearch: vi.fn(),
}));
const measure = vi.hoisted(() => ({ markFirstGraphRows: vi.fn(), scrollIfMeasuring: vi.fn() }));
vi.mock("../../measure/measure", () => measure);
const progress = vi.hoisted(() => ({ listeners: [] as ((e: { payload: GraphProgress }) => void)[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    graphProgress: {
      listen: (cb: (e: { payload: GraphProgress }) => void) => {
        progress.listeners.push(cb);
        return Promise.resolve(() => {});
      },
    },
  },
}));

import { GraphCanvas } from "./GraphCanvas";
import { ROW_HEIGHT } from "./draw";
import { PAGE_SIZE } from "./rowCache";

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
      get: (_t, name) => (name === "measureText" ? (s: string) => ({ width: s.length * 7 }) : () => {}),
      set: () => true,
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  commands.graphLen.mockResolvedValue({ generation: 0, known: 100_000, complete: true });
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve(Array.from({ length: Math.min(end, 100_000) - start }, (_, i) => row(start + i))),
  );
  commands.graphSearch.mockResolvedValue([]);
});
afterEach(() => {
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
        releases.push(() => resolve(Array.from({ length: end - start }, (_, i) => row(start + i))));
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

test("a new generation drops the old rows and keeps the selected commit selected", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} />);
  await frame();
  await frame();
  // The graph is replaced: rows now carry other ids, except the selected one.
  commands.graphRows.mockClear();
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve(Array.from({ length: end - start }, (_, i) => (start + i === 7 ? row(2) : row(start + i, "f")))),
  );
  commands.graphSearch.mockResolvedValue([7]);
  await act(async () => {
    for (const l of progress.listeners) l({ payload: { id: 3, generation: 1, known: 100_000, complete: true } });
  });
  await frame();
  await frame();
  expect(ranges()[0]).toEqual([0, PAGE_SIZE]);
  expect(commands.graphSearch).toHaveBeenCalledWith(3, row(2).oid);
  expect(onSelect).not.toHaveBeenCalled();
  expect(liveText()).toContain("summary 2");
});

test("a selected commit that is gone after a new generation is deselected", async () => {
  const onSelect = vi.fn();
  render(<GraphCanvas repoId={3} selectedOid={row(2).oid} onSelect={onSelect} />);
  await frame();
  commands.graphSearch.mockResolvedValue([]);
  await act(async () => {
    for (const l of progress.listeners) l({ payload: { id: 3, generation: 1, known: 100_000, complete: true } });
  });
  await frame();
  expect(onSelect).toHaveBeenCalledWith(null);
});

test("progress of another repository is ignored", async () => {
  render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  commands.graphRows.mockClear();
  await act(async () => {
    for (const l of progress.listeners) l({ payload: { id: 4, generation: 9, known: 5, complete: true } });
  });
  await frame();
  expect(commands.graphRows).not.toHaveBeenCalled();
});

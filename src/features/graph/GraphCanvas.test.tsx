import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { GraphProgress, GraphRow } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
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
    graphProgress: {
      listen: (cb: (e: { payload: GraphProgress }) => void) => {
        progress.listeners.push(cb);
        return Promise.resolve(() => {});
      },
    },
  },
}));

import { createRef } from "react";
import { GraphCanvas, type GraphHandle } from "./GraphCanvas";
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

/** The graph the fake core serves. */
let core: {
  generation: number;
  rowAt: (i: number) => GraphRow;
  indexOf: (oid: string) => number | null;
  /** Whether the walk reached the commit and stopped at its limit before loading it. */
  pastLimit?: (oid: string) => boolean;
};
const plainIndex = (oid: string) => (/^\d{40}$/.test(oid) ? Number(oid) : null);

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
  commands.graphLen.mockResolvedValue({ generation: 0, known: 100_000, complete: true });
  texts = [];
  core = { generation: 0, rowAt: (i) => row(i), indexOf: plainIndex };
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({
      generation: core.generation,
      rows: Array.from({ length: Math.max(0, Math.min(end, 100_000) - start) }, (_, i) => core.rowAt(start + i)),
    }),
  );
  commands.graphIndexOf.mockImplementation((_id: number, oid: string) =>
    Promise.resolve({ generation: core.generation, index: core.indexOf(oid), past_limit: core.pastLimit?.(oid) ?? false }),
  );
});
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

/** The core replaces the graph and says so. */
async function replaceGraph(generation: number, known = 100_000, complete = true, truncated = false) {
  await act(async () => {
    for (const l of progress.listeners) l({ payload: { id: 3, generation, known, complete, truncated, scope: "All", limit: 100_000, email: null } });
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
  commands.graphLen.mockResolvedValue({ generation: 0, known: LIMIT, complete: true, truncated: true });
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
  await replaceGraph(1, 5000, true, true);
  await frame();
  expect(screen.getByText(`Showing the newest ${(5000).toLocaleString()} commits. Change the limit in Settings.`)).toBeTruthy();
});

test("revealing a commit older than the loaded commits says so once the walk is complete", async () => {
  serveTruncated();
  commands.graphLen.mockResolvedValue({ generation: 0, known: 500, complete: false, truncated: false });
  const handle = createRef<GraphHandle>();
  render(<GraphCanvas ref={handle} repoId={3} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await act(async () => handle.current!.reveal(row(5000).oid));
  // Still walking: it may yet be reached.
  expect(notice.notifyInfo).not.toHaveBeenCalled();
  await replaceGraph(0, LIMIT, true, true);
  // Information, not an error.
  expect(notice.notifyInfo).toHaveBeenCalledTimes(1);
  expect(notice.notifyInfo).toHaveBeenCalledWith(older);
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
  await replaceGraph(1, LIMIT, true, true);
  expect(onSelect).toHaveBeenCalledWith(null);
  expect(notice.notifyInfo).toHaveBeenCalledWith(older);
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

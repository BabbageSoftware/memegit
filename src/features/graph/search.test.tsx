/**
 * Tests of the commit search bar (`SearchBox.tsx`) against stand-in core commands: the pause
 * before asking, answers of replaced graphs and superseded queries, moving between matches,
 * and the count's wording.
 */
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
  graphSearch: vi.fn(),
}));
vi.mock("../../measure/measure", () => ({ markFirstGraphRows: vi.fn(), scrollIfMeasuring: vi.fn() }));
const progress = vi.hoisted(() => ({ listeners: [] as ((e: { payload: GraphProgress }) => void)[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    graphProgress: {
      listen: (cb: (e: { payload: GraphProgress }) => void) => {
        progress.listeners.push(cb);
        return Promise.resolve(() => (progress.listeners = progress.listeners.filter((l) => l !== cb)));
      },
    },
  },
}));

import { createRef, useRef, useState } from "react";
import { ROW_HEIGHT } from "./draw";
import { GraphCanvas, type GraphHandle } from "./GraphCanvas";
import { PAGE_SIZE } from "./rowCache";
import { SEARCH_PAUSE_MS, SearchBox } from "./SearchBox";

const ROWS = 100_000;
const VIEWPORT = 600;

function row(index: number): GraphRow {
  return {
    oid: String(index).padStart(40, "0"),
    lane: 0,
    color: 0,
    edges: [],
    is_merge: false,
    summary: `summary ${index}`,
    author: "ana",
    time: 0,
    refs: [],
  };
}

let frames: FrameRequestCallback[] = [];
async function frame() {
  await act(async () => {
    const run = frames;
    frames = [];
    for (const cb of run) cb(performance.now());
    await new Promise((r) => setTimeout(r, 0));
  });
}

let generation = 0;

beforeEach(() => {
  vi.clearAllMocks();
  progress.listeners = [];
  frames = [];
  generation = 0;
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(VIEWPORT);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? () => ({ width: 10 }) : () => {}), set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  commands.graphLen.mockImplementation(() => Promise.resolve({ generation, known: ROWS, complete: true }));
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({ generation, rows: Array.from({ length: Math.max(0, Math.min(end, ROWS) - start) }, (_, i) => row(start + i)) }),
  );
  commands.graphIndexOf.mockImplementation((_id: number, oid: string) => Promise.resolve({ generation, index: Number(oid) }));
});
afterEach(() => {
  resetViews();
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** What the search box says about its matches. */
const count = () => document.getElementById(screen.getByRole("searchbox").getAttribute("aria-describedby")!)!.textContent;

/** The search box over a stand-in graph that records what it was asked to show. */
function renderBox() {
  const graph = createRef<GraphHandle>();
  const shown: [number, number][] = [];
  const handle: GraphHandle = {
    reveal: () => {},
    showRow: (index, gen) => void shown.push([index, gen]),
    focus: vi.fn(),
    setScope: vi.fn(),
  };
  (graph as { current: GraphHandle | null }).current = handle;
  render(<SearchBox repoId={3} graph={graph} />);
  return { shown, handle, input: screen.getByRole("searchbox", { name: "Search commits" }) };
}

test("typing in SearchBox calls graph_search after a 150 ms pause and shows the match count", async () => {
  vi.useFakeTimers();
  expect(SEARCH_PAUSE_MS).toBe(150);
  const answers: ((m: unknown) => void)[] = [];
  commands.graphSearch.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const { input } = renderBox();

  fireEvent.change(input, { target: { value: "f" } });
  await act(async () => void vi.advanceTimersByTime(100));
  fireEvent.change(input, { target: { value: "fix" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS - 1));
  expect(commands.graphSearch).not.toHaveBeenCalled();
  await act(async () => void vi.advanceTimersByTime(1));
  expect(commands.graphSearch).toHaveBeenCalledTimes(1);
  expect(commands.graphSearch).toHaveBeenCalledWith(3, "fix");

  await act(async () => answers[0]({ generation: 0, complete: true, rows: [2, 5, 9] }));
  expect(count()).toBe("3 matches");

  // A newer query supersedes an older answer still on its way.
  fireEvent.change(input, { target: { value: "fixes" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  fireEvent.change(input, { target: { value: "fixed" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[2]({ generation: 0, complete: true, rows: [] }));
  expect(count()).toBe("No matches");
  await act(async () => answers[1]({ generation: 0, complete: true, rows: [1, 2, 3, 4] }));
  expect(count()).toBe("No matches");

  // An empty query clears without asking the core.
  fireEvent.change(input, { target: { value: "" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  expect(commands.graphSearch).toHaveBeenCalledTimes(3);
  expect(count()).toBe("");
});

test("a search answer for a replaced graph is dropped and the search runs again", async () => {
  vi.useFakeTimers();
  const answers: ((m: unknown) => void)[] = [];
  commands.graphSearch.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const { input, shown } = renderBox();
  fireEvent.change(input, { target: { value: "fix" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[0]({ generation: 0, complete: true, rows: [4, 8] }));
  expect(count()).toBe("2 matches");

  // The core replaces the graph (a reference changed): the matches belong to the old one.
  await act(async () => progress.listeners.forEach((l) => l({ payload: { id: 3, generation: 1, known: 10, complete: false, truncated: false, scope: "All", limit: 1000, email: null } })));
  expect(count()).toBe("");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(shown).toEqual([]);
  expect(commands.graphSearch).toHaveBeenCalledTimes(2);
  // An answer that still comes from the old graph is dropped and asked again.
  await act(async () => answers[1]({ generation: 0, complete: true, rows: [4, 8] }));
  expect(commands.graphSearch).toHaveBeenCalledTimes(3);
  await act(async () => answers[2]({ generation: 1, complete: false, rows: [3] }));
  // Taken while the walk was still running: a lower bound.
  expect(count()).toBe("1+ matches");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(count()).toBe("1 of 1+");
  expect(shown).toEqual([[3, 1]]);
  shown.length = 0;
  // The walk completes: the rows it added are searched too.
  await act(async () => progress.listeners.forEach((l) => l({ payload: { id: 3, generation: 1, known: 99, complete: true, truncated: false, scope: "All", limit: 1000, email: null } })));
  expect(commands.graphSearch).toHaveBeenCalledTimes(4);
  await act(async () => answers[3]({ generation: 1, complete: true, rows: [3, 50] }));
  // The same graph searched again: the match reached is still the one reached.
  expect(count()).toBe("1 of 2");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(shown).toEqual([[50, 1]]);
});

test("Enter and Shift+Enter move to the next and previous match and scroll it into view", async () => {
  const far = 40_000;
  commands.graphSearch.mockResolvedValue({ generation: 0, complete: true, rows: [250, far] });
  const selected: (string | null)[] = [];
  function Harness() {
    const graph = useRef<GraphHandle>(null);
    const [oid, setOid] = useState<string | null>(null);
    return (
      <>
        <SearchBox repoId={3} graph={graph} />
        <GraphCanvas
          ref={graph}
          repoId={3}
          selectedOid={oid}
          onSelect={(o) => {
            selected.push(o);
            setOid(o);
          }}
        />
      </>
    );
  }
  render(<Harness />);
  await frame();
  await frame();
  const scroller = screen.getByLabelText("Commit graph");
  const input = screen.getByRole("searchbox", { name: "Search commits" });
  fireEvent.change(input, { target: { value: "summary" } });
  await act(async () => void (await new Promise((r) => setTimeout(r, SEARCH_PAUSE_MS + 20))));
  expect(count()).toBe("2 matches");

  const inView = (index: number) =>
    index * ROW_HEIGHT >= scroller.scrollTop && (index + 1) * ROW_HEIGHT <= scroller.scrollTop + VIEWPORT;
  const press = async (shiftKey = false) => {
    fireEvent.keyDown(input, { key: "Enter", shiftKey });
    await frame();
    await frame();
  };

  commands.graphRows.mockClear();
  await press();
  expect(count()).toBe("1 of 2");
  expect(inView(250)).toBe(true);
  expect(selected.at(-1)).toBe(row(250).oid);
  await press();
  expect(count()).toBe("2 of 2");
  expect(inView(far)).toBe(true);
  expect(selected.at(-1)).toBe(row(far).oid);
  // Only the pages around each match were read, never those between.
  const pages = commands.graphRows.mock.calls.map(([, s]) => Math.floor(s / PAGE_SIZE));
  expect(pages.every((p) => p <= 3 || p >= far / PAGE_SIZE - 3)).toBe(true);
  expect(pages.length).toBeLessThanOrEqual(8);
  // Next from the last wraps to the first; previous from the first wraps to the last.
  await press();
  expect(count()).toBe("1 of 2");
  expect(inView(250)).toBe(true);
  await press(true);
  expect(count()).toBe("2 of 2");
  expect(inView(far)).toBe(true);
  await press(true);
  expect(count()).toBe("1 of 2");
  expect(selected.at(-1)).toBe(row(250).oid);

  // Escape clears the query and returns focus to the graph.
  input.focus();
  fireEvent.keyDown(input, { key: "Escape" });
  expect((input as HTMLInputElement).value).toBe("");
  expect(count()).toBe("");
  expect(document.activeElement).toBe(scroller);
});

test("an answer arriving while the next query waits out its pause is dropped", async () => {
  vi.useFakeTimers();
  const answers: ((m: unknown) => void)[] = [];
  commands.graphSearch.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const { input, shown } = renderBox();
  fireEvent.change(input, { target: { value: "fix" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  // Typing goes on before the answer comes; the answer is for text no longer in the box.
  fireEvent.change(input, { target: { value: "fixup" } });
  await act(async () => answers[0]({ generation: 0, complete: true, rows: [1, 2, 3] }));
  expect(count()).toBe("");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(shown).toEqual([]);
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  expect(commands.graphSearch).toHaveBeenLastCalledWith(3, "fixup");
  await act(async () => answers[1]({ generation: 0, complete: false, rows: [] }));
  expect(count()).toBe("No matches yet");
});

test("a search the core stopped at its most matches shows its count with + and names no commits searched (B266)", async () => {
  vi.useFakeTimers();
  const answers: ((m: unknown) => void)[] = [];
  commands.graphSearch.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const { input } = renderBox();
  const rows = Array.from({ length: 10000 }, (_, i) => i);
  fireEvent.change(input, { target: { value: "e" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[0]({ generation: 0, complete: true, truncated: false, capped: true, searched: 10412, rows }));
  expect(count()).toBe("10000+ matches");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(count()).toBe("1 of 10000+");
  // From a graph cut at its limit too: `searched` is where the search stopped, so it is not named.
  fireEvent.change(input, { target: { value: "ee" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[1]({ generation: 0, complete: true, truncated: true, capped: true, searched: 10412, rows }));
  expect(count()).toBe("10000+ matches");
  // An answer not capped, from a complete walk, is exact.
  fireEvent.change(input, { target: { value: "eee" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[2]({ generation: 0, complete: true, truncated: false, capped: false, searched: 20000, rows }));
  expect(count()).toBe("10000 matches");
  vi.useRealTimers();
});

test("a search of a graph cut at its limit says its results are from the newest commits", async () => {
  vi.useFakeTimers();
  const answers: ((m: unknown) => void)[] = [];
  commands.graphSearch.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const { input } = renderBox();
  const newest = `in the newest ${(1000).toLocaleString()} commits`;
  fireEvent.change(input, { target: { value: "fix" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[0]({ generation: 0, complete: true, truncated: true, searched: 1000, rows: [4, 8] }));
  expect(count()).toBe(`2 matches ${newest}`);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(count()).toBe(`1 of 2 ${newest}`);
  fireEvent.change(input, { target: { value: "nothing" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[1]({ generation: 0, complete: true, truncated: true, searched: 1000, rows: [] }));
  expect(count()).toBe(`No matches ${newest}`);
  fireEvent.change(input, { target: { value: "one" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[2]({ generation: 0, complete: true, truncated: true, searched: 1000, rows: [7] }));
  expect(count()).toBe(`1 match ${newest}`);
  // A graph that holds its whole history says nothing more.
  fireEvent.change(input, { target: { value: "all" } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => answers[3]({ generation: 0, complete: true, truncated: false, searched: 1000, rows: [7] }));
  expect(count()).toBe("1 match");
  vi.useRealTimers();
});

test("the count names a scope that is not All, and says where a cut history stopped in every scope", async () => {
  vi.useFakeTimers();
  const answers: ((m: unknown) => void)[] = [];
  commands.graphSearch.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const { input } = renderBox();
  const ask = async (q: string, answer: object) => {
    fireEvent.change(input, { target: { value: q } });
    await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
    await act(async () => answers[answers.length - 1]({ generation: 0, complete: true, searched: 1000, limit: 1000, ...answer }));
  };
  const rows12 = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
  // In a narrow scope N is the limit the graph was built with, not the rows searched.
  const n = (5000).toLocaleString();

  await ask("fix", { scope: "CurrentBranch", truncated: false, rows: rows12 });
  expect(count()).toBe("12 matches in this branch");
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(count()).toBe("3 of 12 in this branch");
  await ask("nothing", { scope: "CurrentBranch", truncated: false, rows: [] });
  expect(count()).toBe("No matches in this branch");
  await ask("cut", { scope: "CurrentBranch", truncated: true, searched: 5000, limit: 5000, rows: rows12 });
  expect(count()).toBe(`12 matches in the newest ${n} commits of this branch`);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(count()).toBe(`1 of 12 in the newest ${n} commits of this branch`);
  await ask("cut none", { scope: "CurrentBranch", truncated: true, searched: 5000, limit: 5000, rows: [] });
  expect(count()).toBe(`No matches in the newest ${n} commits of this branch`);

  await ask("mine", { scope: "Mine", truncated: false, rows: [4, 8] });
  expect(count()).toBe("2 matches in your commits");
  await ask("mine cut", { scope: "Mine", truncated: true, searched: 37, limit: 5000, rows: [4, 8] });
  expect(count()).toBe(`2 matches in your commits among the newest ${n}`);
  await ask("mine cut none", { scope: "Mine", truncated: true, searched: 37, limit: 5000, rows: [] });
  expect(count()).toBe(`No matches in your commits among the newest ${n}`);

  await ask("all", { scope: "All", truncated: true, rows: [4, 8] });
  expect(count()).toBe(`2 matches in the newest ${(1000).toLocaleString()} commits`);
  await ask("whole", { scope: "All", truncated: false, rows: [4] });
  expect(count()).toBe("1 match");
  vi.useRealTimers();
});

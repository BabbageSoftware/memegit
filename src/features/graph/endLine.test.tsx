/**
 * The line below the rows (a graph cut at its limit) is handed to React only when it changes:
 * news of the graph that leaves it as it was renders nothing (B242).
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { GraphLength_Serialize, GraphProgress_Serialize, GraphRow } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
}));
const progress = vi.hoisted(() => ({ send: null as ((p: { payload: GraphProgress_Serialize }) => void) | null }));
vi.mock("../../measure/measure", () => ({ markFirstGraphRows: vi.fn(), scrollIfMeasuring: vi.fn() }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    graphProgress: {
      listen: (cb: (p: { payload: GraphProgress_Serialize }) => void) => {
        progress.send = cb;
        return Promise.resolve(() => {});
      },
    },
  },
}));

const lines = vi.hoisted(() => ({ endLine: 0 }));
vi.mock("./limitText", async (original) => {
  const real = await original<typeof import("./limitText")>();
  return {
    ...real,
    endLine: (...args: Parameters<typeof real.endLine>) => {
      lines.endLine++;
      return real.endLine(...args);
    },
  };
});

import { resetViews } from "../layout/viewState";
import { GraphCanvas } from "./GraphCanvas";

const ROWS = 30;
const row = (i: number): GraphRow => ({ oid: String(i).padStart(40, "0"), lane: 0, color: 0, edges: [], is_merge: false, summary: `s ${i}`, author: "a", time: 0, refs: [] });
const LEN: GraphLength_Serialize = { generation: 0, known: ROWS, complete: true, truncated: true, scope: "All", limit: ROWS, email: null };
let frames: FrameRequestCallback[] = [];
const frame = () =>
  act(async () => {
    const run = frames;
    frames = [];
    for (const cb of run) cb(performance.now());
    await new Promise((r) => setTimeout(r, 0));
  });

beforeEach(() => {
  frames = [];
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (s: string) => ({ width: s.length * 7 }) : () => {}), set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  commands.graphLen.mockResolvedValue(LEN);
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({ generation: 0, rows: Array.from({ length: Math.max(0, Math.min(end, ROWS) - start) }, (_, i) => row(start + i)) }),
  );
  commands.graphIndexOf.mockResolvedValue({ generation: 0, index: null, past_limit: false, outside_scope: false });
});
afterEach(() => {
  resetViews();
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("news that leaves the end line as it was renders nothing; a change of it still renders it (B242)", async () => {
  // The owner's references getter is read twice on each render of the graph: it counts renders.
  let renders = 0;
  const refs = () => {
    renders++;
    return null;
  };
  render(<GraphCanvas repoId={4} selectedOid={null} onSelect={() => {}} refs={refs} />);
  await frame();
  await frame();
  const line = await screen.findByText(/30/);
  expect(line).toBeTruthy();
  const before = renders;
  for (let i = 0; i < 10; i++) {
    await act(async () => progress.send!({ payload: { id: 4, ...LEN } }));
    await frame();
  }
  expect(renders).toBe(before);
  // A new limit: a new line.
  await act(async () => progress.send!({ payload: { id: 4, ...LEN, generation: 1, limit: 20, known: 20 } }));
  await frame();
  expect(renders).toBeGreaterThan(before);
  expect(screen.getByText(/20/)).toBeTruthy();
});

test("each piece of news about the graph works out the end line once", async () => {
  render(<GraphCanvas repoId={4} selectedOid={null} onSelect={() => {}} />);
  await frame();
  await frame();
  expect(await screen.findByText(/30/)).toBeTruthy();
  lines.endLine = 0;
  for (let i = 0; i < 10; i++) {
    await act(async () => progress.send!({ payload: { id: 4, ...LEN } }));
    await frame();
  }
  expect(lines.endLine).toBe(10);
});

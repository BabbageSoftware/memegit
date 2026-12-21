import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({ measureMark: vi.fn() }));
vi.mock("../ipc/bindings", () => ({ commands }));

import { markFirstFrame, runScrollScript, SCROLL_DURATION_MS, scrollStats } from "./measure";

/** A manual frame clock: `step(ms)` runs the callbacks queued for the next frame. */
let queued: FrameRequestCallback[] = [];
let clock = 0;
function step(ms: number) {
  clock += ms;
  const run = queued;
  queued = [];
  for (const cb of run) cb(clock);
}
async function steps(ms: number, count: number) {
  for (let i = 0; i < count; i++) {
    step(ms);
    await Promise.resolve();
  }
}

beforeEach(() => {
  queued = [];
  clock = 0;
  commands.measureMark.mockReset().mockResolvedValue(undefined);
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => queued.push(cb));
});
afterEach(() => vi.unstubAllGlobals());

test("scrollStats counts frames over 16.7 ms and the 95th percentile", () => {
  const durations = [...Array(94).fill(8), 17, 18, 20, 30, 40, 50];
  expect(scrollStats(durations, 2)).toEqual({ frames: 100, over_budget: 6, blank_rows: 2, p95_ms: 17 });
  expect(scrollStats([], 0)).toEqual({ frames: 0, over_budget: 0, blank_rows: 0, p95_ms: 0 });
});

test("markFirstFrame sends FirstFrame once, only after a frame is presented", async () => {
  markFirstFrame();
  markFirstFrame();
  await steps(16, 1);
  expect(commands.measureMark).not.toHaveBeenCalled();
  await steps(16, 1);
  expect(commands.measureMark).toHaveBeenCalledTimes(1);
  expect(commands.measureMark).toHaveBeenCalledWith("FirstFrame", null);
});

function scroller() {
  const el = document.createElement("div");
  Object.defineProperty(el, "scrollHeight", { value: 100_000 });
  Object.defineProperty(el, "clientHeight", { value: 1_000 });
  return el;
}

test("runScrollScript travels the whole height in the set time and reports every frame", async () => {
  const el = scroller();
  el.dataset.blankRows = "0";
  const done = runScrollScript(el);
  await steps(10, 2); // first paint at the top
  el.dataset.blankRows = "1"; // one blank row in each of the next frames
  const frames = SCROLL_DURATION_MS / 10;
  await steps(10, frames + 1);
  el.dataset.blankRows = "0";
  await steps(10, 2);
  const stats = await done;
  expect(el.scrollTop).toBe(99_000);
  expect(stats.frames).toBe(frames);
  expect(stats.over_budget).toBe(0);
  expect(stats.blank_rows).toBe(frames + 1);
  expect(commands.measureMark).toHaveBeenCalledWith("ScrollDone", stats);
});

test("runScrollScript rejects when the graph does not report blank rows", async () => {
  const done = runScrollScript(scroller());
  const rejected = expect(done).rejects.toThrow(/data-blank-rows/);
  await steps(10, 3);
  await rejected;
  expect(commands.measureMark).not.toHaveBeenCalled();
});

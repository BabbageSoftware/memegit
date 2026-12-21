import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({ measureMark: vi.fn(), measureConfig: vi.fn() }));
vi.mock("../ipc/bindings", () => ({ commands }));

import { markFirstFrame, runScrollScript, SCROLL_DURATION_MS, scrollIfMeasuring, scrollStats } from "./measure";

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

/** The gate's verdict: at least 95% of 60 fps slots were not missed. */
const passes = (s: { frames: number; over_budget: number }) => s.frames > 0 && (s.frames - s.over_budget) / s.frames >= 0.95;

test("scrollStats: twenty 300 ms stalls in a 20 s run fail", () => {
  const intervals = [...Array(20).fill(300), ...Array(1750).fill(8)]; // 6 s + 14 s
  const stats = scrollStats(intervals, 0);
  expect(stats.frames).toBe(1200);
  expect(stats.over_budget).toBe(20 * 17);
  expect(passes(stats)).toBe(false);
});

test("scrollStats: steady 60 Hz with whole-millisecond timestamps misses nothing", () => {
  const intervals = Array.from({ length: 1200 }, (_, i) => (i % 3 === 0 ? 16 : 17));
  const stats = scrollStats(intervals, 0);
  expect(stats.over_budget).toBe(0);
  expect(passes(stats)).toBe(true);
});

test("scrollStats: steady 120 Hz counts 60 fps slots, about half the callbacks", () => {
  const stats = scrollStats(Array(2500).fill(8), 0);
  expect(stats.frames).toBe(1200);
  expect(stats.over_budget).toBe(0);
  expect(passes(stats)).toBe(true);
});

test("scrollStats: one 33 ms interval misses exactly one slot", () => {
  const stats = scrollStats([...Array(100).fill(16.7), 33], 3);
  expect(stats.over_budget).toBe(1);
  expect(stats.blank_rows).toBe(3);
});

test("scrollStats: p95 is the 95th percentile of the raw intervals; no intervals is no frames", () => {
  expect(scrollStats([...Array(94).fill(8), 17, 18, 20, 30, 40, 50], 0).p95_ms).toBe(17);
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

test("runScrollScript travels the whole height in the set time and counts blank rows drawn during it", async () => {
  const el = scroller();
  el.dataset.blankRowsTotal = "7"; // drawn before the run: not counted
  const done = runScrollScript(el);
  await steps(10, 2); // first paint at the top
  const callbacks = SCROLL_DURATION_MS / 10;
  for (let i = 0; i < callbacks + 1; i++) {
    // A blank draw that is replaced before the script's next frame still counts.
    if (i === 5) el.dataset.blankRowsTotal = "10";
    await steps(10, 1);
  }
  await steps(10, 2);
  const stats = await done;
  expect(el.scrollTop).toBe(99_000);
  expect(stats.frames).toBe(1200); // 20 s of 60 fps slots
  expect(stats.over_budget).toBe(0);
  expect(stats.blank_rows).toBe(3);
  expect(commands.measureMark).toHaveBeenCalledWith("ScrollDone", stats);
});

test("runScrollScript rejects when the graph does not keep a blank-row total", async () => {
  const done = runScrollScript(scroller());
  const rejected = expect(done).rejects.toThrow(/data-blank-rows-total/);
  await steps(10, 3);
  await rejected;
  expect(commands.measureMark).not.toHaveBeenCalled();
});

test("runScrollScript rejects when the blank-row total disappears by the end", async () => {
  const el = scroller();
  el.dataset.blankRowsTotal = "0";
  const done = runScrollScript(el);
  const rejected = expect(done).rejects.toThrow(/data-blank-rows-total/);
  await steps(10, 2);
  delete el.dataset.blankRowsTotal;
  await steps(10, SCROLL_DURATION_MS / 10 + 4);
  await rejected;
  expect(commands.measureMark).not.toHaveBeenCalled();
});

test("scrollIfMeasuring runs the scroll script once when --scroll was given", async () => {
  commands.measureConfig.mockResolvedValue({ active: true, scroll: true });
  const el = document.createElement("div");
  el.dataset.blankRowsTotal = "0";
  el.scrollTop = 50;
  scrollIfMeasuring(el);
  scrollIfMeasuring(el);
  await Promise.resolve();
  await Promise.resolve();
  expect(commands.measureConfig).toHaveBeenCalledTimes(1);
  expect(el.scrollTop).toBe(0);
  expect(queued.length).toBe(1);
});

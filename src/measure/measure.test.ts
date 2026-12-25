/**
 * Tests of the interface's half of measurement mode (`measure.ts`): how a scroll run's
 * intervals become frames, missed slots and the 95th percentile; FirstFrame sent once,
 * after a presented frame; the scroll, diff and stage scripts; and one measurement config
 * read per session. The bindings are mocked: no core runs.
 */
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  measureMark: vi.fn(), measureConfig: vi.fn(), refsList: vi.fn(), shellEnvFallback: vi.fn(),
}));
vi.mock("../ipc/bindings", () => ({ commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) } } }));

import {
  DIFF_PATH,
  DIFF_TAG,
  diffPainted,
  markFirstFrame,
  onScrollMeasured,
  runDiffScript,
  runScrollScript,
  runStageScript,
  SCROLL_DURATION_MS,
  scrollIfMeasuring,
  scrollStats,
  stagedListPainted,
} from "./measure";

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
  commands.shellEnvFallback.mockReset().mockResolvedValue(null);
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => queued.push(cb));
  vi.spyOn(performance, "now").mockImplementation(() => clock);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

/** Runs every pending promise callback. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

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
  expect(commands.measureMark).toHaveBeenCalledWith("FirstFrame", null, null);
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
  expect(commands.measureMark).toHaveBeenCalledWith("ScrollDone", stats, null);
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

test("runScrollScript tells onScrollMeasured listeners once ScrollDone is sent", async () => {
  const heard = vi.fn(() => expect(commands.measureMark).toHaveBeenCalledWith("ScrollDone", expect.anything(), null));
  const stop = onScrollMeasured(heard);
  const el = scroller();
  el.dataset.blankRowsTotal = "0";
  const done = runScrollScript(el);
  await steps(10, SCROLL_DURATION_MS / 10 + 6);
  await done;
  expect(heard).toHaveBeenCalledTimes(1);
  stop();
  const again = runScrollScript(el);
  await steps(10, SCROLL_DURATION_MS / 10 + 6);
  await again;
  expect(heard).toHaveBeenCalledTimes(1);
});

test("runDiffScript selects the 2,000-line commit and times click to painted editor, first and warm", async () => {
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [],
    remotes: [],
    tags: [
      { name: "v1", oid: "1".repeat(40) },
      { name: DIFF_TAG, oid: "d".repeat(40) },
    ],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  });
  const opened: string[] = [];
  let closes = 0;
  const select = vi.fn(() => {
    // The details panel appears a frame later; clicking its file paints an editor.
    requestAnimationFrame(() => {
      const other = document.createElement("button");
      other.dataset.diffFile = "data/other.txt";
      const file = document.createElement("button");
      file.dataset.diffFile = DIFF_PATH;
      file.onclick = () => {
        opened.push(file.dataset.diffFile!);
        diffPainted();
      };
      const close = document.createElement("button");
      close.dataset.diffClose = "";
      close.onclick = () => closes++;
      document.body.append(other, file, close);
    });
  });
  const done = runDiffScript(4, select);
  await Promise.resolve();
  await Promise.resolve();
  expect(commands.refsList).toHaveBeenCalledWith(4);
  expect(select).toHaveBeenCalledWith("d".repeat(40));
  await steps(10, 12);
  const times = await done;
  expect(opened).toEqual([DIFF_PATH, DIFF_PATH]);
  expect(closes).toBe(1); // the warm diff stays open
  expect(times).toEqual([20, 20]); // click, then two frames until the editor is presented
  expect(commands.measureMark.mock.calls).toEqual([
    ["DiffShown", null, 20],
    ["DiffShown", null, 20],
  ]);
});

test("runDiffScript rejects when the fixture has no 2,000-line commit", async () => {
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  await expect(runDiffScript(4, () => {})).rejects.toThrow(DIFF_TAG);
  expect(commands.measureMark).not.toHaveBeenCalled();
});

test("runStageScript times the click on Stage until the staged list showing the file is presented", async () => {
  const folder = document.createElement("button");
  folder.dataset.stagePath = "new-folder/";
  const file = document.createElement("button");
  file.dataset.stagePath = "dir/a.txt";
  // The staged list is repainted two frames after the click: first without the file
  // (an older status), then with it.
  file.onclick = () =>
    requestAnimationFrame(() => {
      stagedListPainted(["other.txt"]);
      requestAnimationFrame(() => stagedListPainted(["dir/a.txt", "other.txt"]));
    });
  folder.onclick = () => {
    throw new Error("an untracked folder is never the one timed");
  };
  document.body.append(folder, file);
  const done = runStageScript();
  await flush(); // the environment lookup has already ended
  await steps(10, 6);
  expect(await done).toBe(40); // two frames to the repaint, two more until it is presented
  expect(commands.measureMark.mock.calls).toEqual([["StageShown", null, 40]]);
  folder.remove();
  file.remove();
});

for (const outcome of ["resolved", "rejected"] as const) {
  test(`runStageScript clicks only after the environment lookup has ended (${outcome})`, async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    let settle!: () => void;
    commands.shellEnvFallback.mockReturnValue(
      new Promise((resolve, reject) => (settle = () => (outcome === "resolved" ? resolve("shell timed out") : reject(new Error("no runner"))))),
    );
    const file = document.createElement("button");
    file.dataset.stagePath = "a.txt";
    const clicks: number[] = [];
    file.onclick = () => {
      clicks.push(clock);
      requestAnimationFrame(() => stagedListPainted(["a.txt"]));
    };
    document.body.append(file);
    const done = runStageScript();
    await steps(10, 5);
    expect(clicks).toEqual([]);
    settle();
    await flush();
    await steps(10, 4);
    expect(clicks).toHaveLength(1);
    // Timed from the click, not from the start of the wait.
    expect(await done).toBe(30);
    expect(error).toHaveBeenCalledTimes(outcome === "rejected" ? 1 : 0);
    file.remove();
  });
}

test("a session asks the core for the measurement config once, for the scroll and the stage scripts together", async () => {
  vi.resetModules();
  const fresh = await import("./measure");
  commands.measureConfig.mockReset().mockResolvedValue({ active: false, scroll: false, stage: false });
  const el = document.createElement("div");
  fresh.scrollIfMeasuring(el);
  fresh.stageIfMeasuring();
  fresh.stageIfMeasuring();
  await flush();
  expect(commands.measureConfig).toHaveBeenCalledTimes(1);
  expect(queued.length).toBe(0);
});

test("a failed measurement config read is logged once and runs neither script", async () => {
  vi.resetModules();
  const fresh = await import("./measure");
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});
  commands.measureConfig.mockReset().mockRejectedValue(new Error("no"));
  fresh.scrollIfMeasuring(document.createElement("div"));
  fresh.stageIfMeasuring();
  await flush();
  expect(commands.measureConfig).toHaveBeenCalledTimes(1);
  expect(logged.mock.calls.filter((c) => c[0] === "measure_config failed")).toHaveLength(1);
  expect(commands.shellEnvFallback).not.toHaveBeenCalled();
});

/**
 * The interface's half of measurement mode (`perseus --measure`). Each mark is sent
 * only after a frame has really been presented; the core records the time and, when
 * not in measurement mode, ignores the mark.
 *
 * This file is always compiled in: no build flag removes it. On every launch it sends
 * `FirstFrame` and, once a graph draws real rows, `FirstGraphRows` (both through
 * `measure_mark`), and asks `measure_config` once, the first time the graph is complete or
 * the working changes panel shows unstaged files. The scroll, diff and stage scripts, and
 * their other marks and requests, run only when that config asks for them.
 */
import { commands, type MeasureConfig, type MeasureMark, type RepoId, type ScrollStats } from "../ipc/bindings";

/** One frame slot at 60 frames per second: the budget, whatever the display's refresh rate. */
export const FRAME_SLOT_MS = 1000 / 60;
/** How long the scripted scroll takes to travel the whole graph. */
export const SCROLL_DURATION_MS = 20_000;

/** Each mark asked for, as the promise that resolves once it has been sent. */
const sent = new Map<MeasureMark, Promise<void>>();

/** Resolves after the next frame has been presented: the second of two nested frames. */
function afterNextPaint(): Promise<void> {
  return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
}

/** Sends one mark to the core through `measure_mark`; a failure is logged to the console only. */
function send(name: MeasureMark, extra: ScrollStats | null, durationMs: number | null = null) {
  commands.measureMark(name, extra, durationMs).then(undefined, (e) => console.error("measure_mark failed", e));
}

/**
 * Sends `name` once, after the frame now being prepared has been presented. Resolves
 * once it has been sent; a second call gets the same promise, so it never resolves
 * sooner (StrictMode runs an effect twice).
 */
function markAfterPaint(name: MeasureMark): Promise<void> {
  let marked = sent.get(name);
  if (marked === undefined) {
    marked = afterNextPaint().then(() => send(name, null));
    sent.set(name, marked);
  }
  return marked;
}

/** Call after the first render has committed. */
export function markFirstFrame(): Promise<void> {
  return markAfterPaint("FirstFrame");
}

/** Call after the first render that draws real graph rows has committed. */
export function markFirstGraphRows(): Promise<void> {
  const marked = markAfterPaint("FirstGraphRows");
  marked.then(() => {
    graphRowsSent = true;
    for (const w of graphRowsWaiters.splice(0)) w();
  });
  return marked;
}

/** Set once the `FirstGraphRows` mark has been sent; {@link afterFirstGraphRows} then resolves at once. */
let graphRowsSent = false;
/** The callers of {@link afterFirstGraphRows} still waiting for the first graph rows. */
const graphRowsWaiters: (() => void)[] = [];

/**
 * Resolves once the first graph rows have been marked, or after `ms` without them (no
 * repository is shown, or its graph is slow): work that may wait starts after the timing
 * measurement mode takes of the first rows, never inside it.
 */
export function afterFirstGraphRows(ms: number): Promise<void> {
  if (graphRowsSent) return Promise.resolve();
  return new Promise((resolve) => {
    graphRowsWaiters.push(resolve);
    setTimeout(resolve, ms);
  });
}

/**
 * Frame statistics, time-weighted against 60 fps, from the intervals between
 * consecutive frames. `frames` is the slots the run lasted, `round(total / slot)`;
 * `over_budget` is the slots missed, `round(d / slot) - 1` (at least 0) per interval.
 * Rounding, not ceiling: WebKit gives whole-millisecond timestamps, so a healthy
 * frame reads 16 or 17 ms and misses nothing, 33 ms misses 1, 300 ms misses 17.
 * `p95_ms` is the 95th percentile of the raw intervals.
 */
export function scrollStats(intervals: number[], blankRows: number): ScrollStats {
  const sorted = [...intervals].sort((a, b) => a - b);
  const p95 = sorted.length === 0 ? 0 : sorted[Math.ceil(sorted.length * 0.95) - 1];
  const total = intervals.reduce((sum, d) => sum + d, 0);
  const missed = intervals.reduce((sum, d) => sum + Math.max(0, Math.round(d / FRAME_SLOT_MS) - 1), 0);
  return {
    frames: Math.round(total / FRAME_SLOT_MS),
    over_budget: missed,
    blank_rows: blankRows,
    p95_ms: p95,
  };
}

/**
 * Scrolls `el` from top to bottom in {@link SCROLL_DURATION_MS}, by time rather than a
 * fixed step, so slow frames cannot slow the run down. Records the interval between
 * every pair of frames and the blank rows drawn, sends `ScrollDone` with the result
 * (see {@link scrollStats}), and returns it.
 *
 * CONTRACT WITH THE GRAPH: `el` carries `data-blank-rows-total`, a running
 * total that only grows. On every draw the graph adds the number of visible rows it
 * drew without their data. The script reads the total once before the run and once
 * after it and reports the difference, so a blank frame that is redrawn before the
 * script looks is still counted; any miscount errs high. If the attribute is missing
 * at the start or the end, the run rejects instead of reporting zero blank rows.
 */
export async function runScrollScript(el: HTMLElement): Promise<ScrollStats> {
  const blankTotal = () => {
    const value = el.dataset.blankRowsTotal;
    if (value === undefined) throw new Error("runScrollScript: the graph does not keep data-blank-rows-total");
    return Number(value);
  };
  el.scrollTop = 0;
  await afterNextPaint();
  const before = blankTotal();
  const intervals: number[] = [];
  await new Promise<void>((resolve) => {
    let start = -1;
    let previous = -1;
    const frame = (now: number) => {
      if (start < 0) start = now;
      else intervals.push(now - previous);
      previous = now;
      const progress = Math.min(1, (now - start) / SCROLL_DURATION_MS);
      el.scrollTop = progress * (el.scrollHeight - el.clientHeight);
      if (progress < 1) requestAnimationFrame(frame);
      else resolve();
    };
    requestAnimationFrame(frame);
  });
  // The last position's rows are drawn in the next frames: count them too.
  await afterNextPaint();
  const stats = scrollStats(intervals, blankTotal() - before);
  send("ScrollDone", stats);
  for (const cb of [...scrollListeners]) cb();
  return stats;
}

/** The callbacks {@link onScrollMeasured} holds; each runs after every `ScrollDone`. */
const scrollListeners = new Set<() => void>();

/** Calls `cb` each time a scroll run has sent `ScrollDone`, until the returned function is called. */
export function onScrollMeasured(cb: () => void): () => void {
  scrollListeners.add(cb);
  return () => scrollListeners.delete(cb);
}

/** The history fixture's tag on the commit that changes {@link DIFF_PATH} by 2,000 lines. */
export const DIFF_TAG = "fixture/diff-2000";
/** The history fixture's file the diff script opens: the one {@link DIFF_TAG}'s commit changes. */
export const DIFF_PATH = "data/big.txt";
/** How long the diff script waits for the file list before giving up. */
const DIFF_WAIT_MS = 5_000;

/** Resolves with the time the next diff editor is presented; see {@link diffPainted}. */
let paintWaiter: ((at: number) => void) | null = null;

/**
 * Call when a diff editor's first render has committed. Outside the diff script it does
 * nothing but wait for a frame.
 */
export function diffPainted(): void {
  afterNextPaint().then(() => {
    const waiter = paintWaiter;
    paintWaiter = null;
    waiter?.(performance.now());
  });
}

/** Resolves with the element `find` returns, checking once a frame for up to {@link DIFF_WAIT_MS}. */
function waitForElement(find: () => HTMLElement | undefined, what: string): Promise<HTMLElement> {
  const start = performance.now();
  return new Promise((resolve, reject) => {
    const check = () => {
      const el = find();
      if (el) resolve(el);
      else if (performance.now() - start > DIFF_WAIT_MS) reject(new Error(`runDiffScript: no ${what} appeared`));
      else requestAnimationFrame(check);
    };
    check();
  });
}

/** The details panel's entry for {@link DIFF_PATH}, when the changed files list shows it. */
const diffFile = () =>
  [...document.querySelectorAll<HTMLElement>("[data-diff-file]")].find((el) => el.dataset.diffFile === DIFF_PATH);

/**
 * The diff timing of the scroll run: selects the commit tagged {@link DIFF_TAG} in
 * repository `id` through `select`, then twice clicks {@link DIFF_PATH} in the details
 * panel (an element with `data-diff-file`) and times the click until the editor has
 * been presented, sending each as `DiffShown`. Between the two it closes the diff (the
 * element with `data-diff-close`), so the first includes loading the editor's code and
 * the second does not. The second diff stays open. Resolves with both times.
 */
export async function runDiffScript(id: RepoId, select: (oid: string) => void): Promise<number[]> {
  const refs = await commands.refsList(id);
  const oid = refs.tags.find((t) => t.name === DIFF_TAG)?.oid;
  if (!oid) throw new Error(`runDiffScript: the repository has no tag ${DIFF_TAG}`);
  select(oid);
  const times: number[] = [];
  for (let run = 0; run < 2; run++) {
    if (run > 0) {
      document.querySelector<HTMLElement>("[data-diff-close]")?.click();
      await afterNextPaint();
    }
    const file = await waitForElement(diffFile, `${DIFF_PATH} in the changed files`);
    const shown = new Promise<number>((resolve) => (paintWaiter = resolve));
    const clicked = performance.now();
    file.click();
    const ms = (await shown) - clicked;
    times.push(ms);
    send("DiffShown", null, ms);
  }
  return times;
}

/** The one `measure_config` request of the session, once {@link measureConfigOnce} has made it. */
let configRequested: Promise<MeasureConfig | null> | null = null;

/**
 * The measurement config, asked of the core once per session and shared by
 * {@link scrollIfMeasuring} and {@link stageIfMeasuring}. A failed read is logged once and
 * answers `null`, which runs neither script.
 */
function measureConfigOnce(): Promise<MeasureConfig | null> {
  configRequested ??= commands.measureConfig().then(
    (config) => config,
    (e) => {
      console.error("measure_config failed", e);
      return null;
    },
  );
  return configRequested;
}

/** Set by the first {@link scrollIfMeasuring} call, so later calls do nothing. */
let scrollRequested = false;

/**
 * In measurement mode with `--scroll`, runs {@link runScrollScript} on `el` once; call it
 * when the graph is complete and its rows are drawn. Outside measurement mode it does
 * nothing beyond asking the core once.
 */
export function scrollIfMeasuring(el: HTMLElement): void {
  if (scrollRequested) return;
  scrollRequested = true;
  measureConfigOnce().then((config) => {
    if (config?.scroll) runScrollScript(el).then(undefined, (e) => console.error("scroll script failed", e));
  });
}

/** Resolves with the time the staged list showing `path` is presented; see {@link stagedListPainted}. */
let stageWaiter: { path: string; resolve: (at: number) => void } | null = null;

/**
 * Call after the working changes panel has rendered a status whose staged list is
 * `staged`. Outside the stage script it does nothing.
 */
export function stagedListPainted(staged: string[]): void {
  const waiter = stageWaiter;
  if (!waiter || !staged.includes(waiter.path)) return;
  stageWaiter = null;
  afterNextPaint().then(() => waiter.resolve(performance.now()));
}

/**
 * The staging timing: clicks the Stage button of the first unstaged file (an element
 * with `data-stage-path`, not an untracked folder) and times the click until the staged
 * list showing that file has been presented, sending it as `StageShown`. Resolves with
 * the time. It clicks only once the login shell's environment lookup has ended
 * (`shell_env_fallback` answers then, or fails), so the timing does not include a write's
 * wait for it, which only a write within moments of launch pays.
 */
export async function runStageScript(): Promise<number> {
  await commands.shellEnvFallback().then(
    () => {},
    (e) => console.error("shell_env_fallback failed", e),
  );
  const button = await waitForElement(
    () => [...document.querySelectorAll<HTMLElement>("[data-stage-path]")].find((el) => !el.dataset.stagePath!.endsWith("/")),
    "unstaged file to stage",
  );
  const path = button.dataset.stagePath!;
  const shown = new Promise<number>((resolve) => (stageWaiter = { path, resolve }));
  const clicked = performance.now();
  button.click();
  const ms = (await shown) - clicked;
  send("StageShown", null, ms);
  return ms;
}

/** Set by the first {@link stageIfMeasuring} call, so later calls do nothing. */
let stageRequested = false;

/**
 * In measurement mode with `--stage`, runs {@link runStageScript} once; call it when the
 * working changes panel shows unstaged files. Outside measurement mode it does nothing
 * beyond asking the core once.
 */
export function stageIfMeasuring(): void {
  if (stageRequested) return;
  stageRequested = true;
  measureConfigOnce().then((config) => {
    if (config?.stage) runStageScript().then(undefined, (e) => console.error("stage script failed", e));
  });
}

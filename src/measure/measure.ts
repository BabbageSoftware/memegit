/**
 * The interface's half of measurement mode (`memegit --measure`). Each mark is sent
 * only after a frame has really been presented; the core records the time and, when
 * not in measurement mode, ignores the mark.
 */
import { commands, type MeasureMark, type ScrollStats } from "../ipc/bindings";

/** One frame slot at 60 frames per second: the budget, whatever the display's refresh rate. */
export const FRAME_SLOT_MS = 1000 / 60;
/** How long the scripted scroll takes to travel the whole graph. */
export const SCROLL_DURATION_MS = 20_000;

const sent = new Set<MeasureMark>();

/** Resolves after the next frame has been presented: the second of two nested frames. */
function afterNextPaint(): Promise<void> {
  return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
}

function send(name: MeasureMark, extra: ScrollStats | null) {
  commands.measureMark(name, extra).then(undefined, (e) => console.error("measure_mark failed", e));
}

/** Sends `name` once, after the frame now being prepared has been presented. */
async function markAfterPaint(name: MeasureMark) {
  if (sent.has(name)) return;
  sent.add(name);
  await afterNextPaint();
  send(name, null);
}

/** Call after the first render has committed. */
export function markFirstFrame(): Promise<void> {
  return markAfterPaint("FirstFrame");
}

/** Call after the first render that draws real graph rows has committed. */
export function markFirstGraphRows(): Promise<void> {
  return markAfterPaint("FirstGraphRows");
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
 * CONTRACT WITH THE GRAPH (Task 8): `el` carries `data-blank-rows-total`, a running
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
  return stats;
}

let scrollRequested: Promise<boolean> | null = null;

/**
 * In measurement mode with `--scroll`, runs {@link runScrollScript} on `el` once; call it
 * when the graph is complete and its rows are drawn. Outside measurement mode it does
 * nothing beyond asking the core once.
 */
export function scrollIfMeasuring(el: HTMLElement): void {
  if (scrollRequested) return;
  scrollRequested = commands.measureConfig().then(
    (config) => config.scroll,
    (e) => {
      console.error("measure_config failed", e);
      return false;
    },
  );
  scrollRequested.then((scroll) => {
    if (scroll) runScrollScript(el).then(undefined, (e) => console.error("scroll script failed", e));
  });
}

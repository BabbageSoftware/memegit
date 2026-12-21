/**
 * The interface's half of measurement mode (`memegit --measure`). Each mark is sent
 * only after a frame has really been presented; the core records the time and, when
 * not in measurement mode, ignores the mark.
 */
import { commands, type MeasureMark, type ScrollStats } from "../ipc/bindings";

/** The frame budget at 60 frames per second. */
export const FRAME_BUDGET_MS = 16.7;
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

/** Frame statistics from every frame's duration and the blank rows seen. */
export function scrollStats(durations: number[], blankRows: number): ScrollStats {
  const sorted = [...durations].sort((a, b) => a - b);
  const p95 = sorted.length === 0 ? 0 : sorted[Math.ceil(sorted.length * 0.95) - 1];
  return {
    frames: durations.length,
    over_budget: durations.filter((d) => d > FRAME_BUDGET_MS).length,
    blank_rows: blankRows,
    p95_ms: p95,
  };
}

/**
 * Scrolls `el` from top to bottom in {@link SCROLL_DURATION_MS}, by time rather than a
 * fixed step, so slow frames cannot slow the run down. Records every frame's duration
 * and the blank rows drawn, sends `ScrollDone` with the result, and returns it.
 *
 * Contract with the graph: on every draw it sets `data-blank-rows` on `el` to the
 * number of visible rows it drew without their data. A run where that attribute is
 * missing rejects instead of reporting zero blank rows.
 */
export async function runScrollScript(el: HTMLElement): Promise<ScrollStats> {
  const blankNow = () => {
    const value = el.dataset.blankRows;
    if (value === undefined) throw new Error("runScrollScript: the graph does not report data-blank-rows");
    return Number(value);
  };
  el.scrollTop = 0;
  await afterNextPaint();
  const durations: number[] = [];
  let blankRows = blankNow();
  await new Promise<void>((resolve, reject) => {
    let start = -1;
    let previous = -1;
    const frame = (now: number) => {
      try {
        if (start < 0) start = now;
        else durations.push(now - previous);
        previous = now;
        blankRows += blankNow();
        const progress = Math.min(1, (now - start) / SCROLL_DURATION_MS);
        el.scrollTop = progress * (el.scrollHeight - el.clientHeight);
        if (progress < 1) requestAnimationFrame(frame);
        else resolve();
      } catch (e) {
        reject(e);
      }
    };
    requestAnimationFrame(frame);
  });
  // The last position's rows are drawn in the next frames: count them too.
  await afterNextPaint();
  blankRows += blankNow();
  const stats = scrollStats(durations, blankRows);
  send("ScrollDone", stats);
  return stats;
}

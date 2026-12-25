/**
 * The receipt: the newest step of the active repository, by its main command (its title
 * when it ran none) and the step's whole duration, cut to fit one line.
 */
import type { StepList } from "../steps/store";

/** How many characters of the command the receipt shows. */
export const RECEIPT_MAX_CHARS = 72;

/**
 * `text` in at most `max` code points: when longer, its start and its end with `…`
 * between them, so both the verb and the last arguments stay in sight.
 */
export function middleCut(text: string, max: number): string {
  const points = [...text];
  if (points.length <= max) return text;
  const tail = Math.floor((max - 1) / 3);
  const head = max - 1 - tail;
  return `${points.slice(0, head).join("")}…${points.slice(points.length - tail).join("")}`;
}

/** What the receipt shows of a step: its number (`step`), its `title`, its main `command` (null when it ran none), its `status` (the duration, `did not finish`, `failed` or the exit code) and whether it `failed`. */
export type StepReceipt = { step: number; title: string; command: string | null; status: string; failed: boolean };

/** The newest step's receipt; null before the first. */
export function stepReceipt(list: StepList | null): StepReceipt | null {
  const s = list?.steps[0];
  if (!s) return null;
  // A failed step whose main command exited 0 failed later: "exit 0" would mislead.
  const status = s.ok
    ? `${s.duration_ms} ms`
    : s.main_exit_code === null
      ? "did not finish"
      : s.main_exit_code === 0
        ? "failed"
        : `exit ${s.main_exit_code}`;
  return { step: s.number, title: s.title, command: s.main_command, status, failed: !s.ok };
}

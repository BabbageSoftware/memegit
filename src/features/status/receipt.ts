/** The receipt: the newest Git command of the operation log, cut to fit one line. */
import { useEffect, useState } from "react";
import { events, type OpLogEntry } from "../../ipc/bindings";

/** How many characters of the command the receipt shows. */
export const RECEIPT_MAX_CHARS = 72;

/** A Git command; not the login-shell environment entry nor any other pseudo-entry. */
export function isReceipt(e: OpLogEntry): boolean {
  return e.command.startsWith("git ");
}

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

/** The newest receipt heard from `OpLogAdded` since mount; `null` before the first. */
export function useLastReceipt(): OpLogEntry | null {
  const [last, setLast] = useState<OpLogEntry | null>(null);
  useEffect(() => {
    let live = true;
    const started = events.opLogAdded.listen(({ payload }) => {
      if (live && isReceipt(payload)) setLast((prev) => (prev && prev.seq > payload.seq ? prev : payload));
    });
    return () => {
      live = false;
      started.then(
        (stop) => stop(),
        () => {},
      );
    };
  }, []);
  return last;
}

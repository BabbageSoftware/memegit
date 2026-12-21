/**
 * Which lines of a diff a selection in the diff editor stands for, in the form line
 * staging takes them.
 */
import type { LineSelection } from "../../ipc/bindings";
import type { LineMeta } from "./toDocument";

/**
 * The added and removed lines among document lines `fromLine` to `toLine` (0-based,
 * both included, in either order), grouped by hunk in diff order. Context lines are
 * left out: only changed lines can be staged. Lines outside the document are ignored.
 */
export function selectionFromRange(meta: LineMeta[], fromLine: number, toLine: number): LineSelection[] {
  const first = Math.max(0, Math.min(fromLine, toLine));
  const last = Math.min(meta.length - 1, Math.max(fromLine, toLine));
  const out: LineSelection[] = [];
  for (let i = first; i <= last; i++) {
    const m = meta[i];
    if (m.kind === "Context") continue;
    const current = out[out.length - 1];
    if (current && current.hunk === m.hunk) current.lines.push(m.line);
    else out.push({ hunk: m.hunk, lines: [m.line] });
  }
  return out;
}

/** Every added and removed line of hunk `hunk`, as line staging takes them. */
export function selectionForHunk(meta: LineMeta[], hunk: number): LineSelection[] {
  const lines = meta.filter((m) => m.hunk === hunk && m.kind !== "Context").map((m) => m.line);
  return lines.length > 0 ? [{ hunk, lines }] : [];
}

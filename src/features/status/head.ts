/** HEAD in words, for the header and the status bar. */
import type { HeadState, Refs_Serialize } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";

/** HEAD as the header says it: the branch, `main (no commits yet)` or `detached at abc1234`. */
export function describeHead(head: HeadState | null | undefined): string {
  if (!head) return "unavailable";
  if ("Branch" in head && head.Branch !== undefined) return head.Branch;
  if ("Unborn" in head && head.Unborn !== undefined) return `${head.Unborn} (no commits yet)`;
  return `detached at ${head.Detached.slice(0, 7)}`;
}

/**
 * The status bar's branch: `main ↑2 ↓0` when the branch has an upstream in `refs`, the
 * name alone without one, the header's words for a detached or unborn HEAD, and nothing
 * with no repository. Shown as one line.
 */
export function branchText(head: HeadState | null | undefined, refs: Refs_Serialize | null): string {
  if (!head) return "";
  if ("Branch" in head && head.Branch !== undefined) {
    const local = refs?.locals.find((b) => b.name === head.Branch);
    return oneLine(local?.upstream ? `${local.name} ↑${local.ahead} ↓${local.behind}` : head.Branch);
  }
  return oneLine(describeHead(head));
}

/**
 * `branchText` for a screen reader where it has counts, which arrows would be read as:
 * `main, 2 ahead, 0 behind`; null where it has none.
 */
export function branchSpoken(head: HeadState | null | undefined, refs: Refs_Serialize | null): string | null {
  if (!head || !("Branch" in head) || head.Branch === undefined) return null;
  const local = refs?.locals.find((b) => b.name === head.Branch);
  return local?.upstream ? oneLine(`${local.name}, ${local.ahead} ahead, ${local.behind} behind`) : null;
}

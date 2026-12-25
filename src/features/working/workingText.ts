/**
 * The words of the working row: what the status holds, in this order, leaving out what is
 * zero: the operation in progress, then the conflicted, staged, changed (unstaged entries
 * that are not untracked) and untracked entries, each counted as the status lists them (an
 * untracked folder is one entry).
 */
import type { Status } from "../../ipc/bindings";

/** The words for each operation in progress, the summary's first part. */
const IN_PROGRESS: Record<NonNullable<Status["in_progress"]>, string> = {
  Merge: "Merge in progress",
  Rebase: "Rebase in progress",
  CherryPick: "Cherry-pick in progress",
  Revert: "Revert in progress",
};

/** The summary's parts, in the order the file's header gives; [] when there is nothing to name; null before the first status. */
export function workingParts(status: Status | null): string[] | null {
  if (status === null) return null;
  const untracked = status.unstaged.filter((c) => c.kind === "Untracked").length;
  const counts: [number, string][] = [
    [status.conflicted.length, "conflicted"],
    [status.staged.length, "staged"],
    [status.unstaged.length - untracked, "changed"],
    [untracked, "untracked"],
  ];
  const parts = status.in_progress ? [IN_PROGRESS[status.in_progress]] : [];
  for (const [n, what] of counts) if (n > 0) parts.push(`${n} ${what}`);
  return parts;
}

/** Parts joined by " · "; "No changes" for []; "" for null. */
export function workingSummary(status: Status | null): string {
  return summaryOf(workingParts(status));
}

/** "Working changes: a, b" | "Working changes: no changes" | "Working changes" (before the first status). */
export function workingName(status: Status | null): string {
  return nameOf(workingParts(status));
}

/** `workingSummary` of parts already worked out. */
export function summaryOf(parts: string[] | null): string {
  if (parts === null) return "";
  return parts.length === 0 ? "No changes" : parts.join(" · ");
}

/** `workingName` of parts already worked out. */
export function nameOf(parts: string[] | null): string {
  if (parts === null) return "Working changes";
  return `Working changes: ${parts.length === 0 ? "no changes" : parts.join(", ")}`;
}

/**
 * The rows of the operation log panel: the active repository's steps, each holding the
 * log entries of its commands, and the commands of no step (helper reads, a clone, the
 * login-shell lookup) as plain rows, all newest first.
 *
 * An entry whose step is no longer listed (it fell off the timeline) stays as a plain
 * row, so no command leaves the log before the core drops it. An entry of a step not
 * listed yet (the timeline is read after the command is logged) is a plain row until the
 * timeline arrives.
 */
import type { OpLogEntry, RepoId } from "../../ipc/bindings";
import type { StepInfo, StepList } from "../steps/store";

/** One row of the log: a step of the repository with its entries (oldest first), or a single entry shown on its own. */
export type TimelineRow = { kind: "step"; step: StepInfo; entries: OpLogEntry[] } | { kind: "entry"; entry: OpLogEntry };

/** When a row started, and its tie-breaker: its `seq` (a step's: its newest entry's, -1 with none). */
function order(row: TimelineRow): [number, number] {
  if (row.kind === "entry") return [row.entry.started_ms, row.entry.seq];
  const last = row.entries[row.entries.length - 1];
  return [row.step.started_ms, last ? last.seq : -1];
}

/** `entries` (any order) and repository `repoId`'s steps as rows, newest first. */
export function timelineRows(entries: OpLogEntry[], list: StepList | null, repoId: RepoId | null): TimelineRow[] {
  const steps = new Map<number, OpLogEntry[]>();
  if (repoId !== null) for (const s of list?.steps ?? []) steps.set(s.number, []);
  const rows: TimelineRow[] = [];
  for (const e of entries) {
    const repo = e.repo ?? null;
    const step = e.step ?? null;
    if (repoId === null) {
      if (step === null) rows.push({ kind: "entry", entry: e });
      continue;
    }
    if (repo === repoId && step !== null && steps.has(step)) steps.get(step)!.push(e);
    else if (repo === repoId || (repo === null && step === null)) rows.push({ kind: "entry", entry: e });
  }
  if (repoId !== null) {
    for (const s of list?.steps ?? []) {
      const own = steps.get(s.number)!;
      own.sort((a, b) => a.seq - b.seq);
      rows.push({ kind: "step", step: s, entries: own });
    }
  }
  const keyed = rows.map((row) => ({ row, key: order(row) }));
  keyed.sort((a, b) => b.key[0] - a.key[0] || b.key[1] - a.key[1]);
  return keyed.map((k) => k.row);
}

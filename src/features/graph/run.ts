/**
 * A run of the graph: two or more commits along one line, newest first, each the first
 * parent of the one above it, as the core answered them (`graph_run`). It has an anchor
 * (the commit it was started from, selected alone before it) at one end and a far end at
 * the other. It is held by commit ids; a commit's `row` means something only in the graph
 * generation that answered.
 */
import type { RunCommit } from "../../ipc/bindings";

/** What is said of a run of N commits, in the graph's live region and the details' heading. */
export const selectedText = (n: number) => `${n} commits selected`;
/** What is said of a run that stopped at the most commits a run holds (the core's `MAX_RUN`). */
export const CAPPED = "A selection holds at most 200 commits.";

/**
 * A run: its `anchor`'s id, its `commits` (newest first, at least 2, the anchor at one end), and
 * `capped`, set when it stopped at the most commits a run holds.
 */
export type Run = { anchor: string; commits: RunCommit[]; capped: boolean };

/** The run the core answered from `anchor`; null under 2 commits or when the anchor is not an end. */
export const runOf = (anchor: string, answer: { commits: RunCommit[]; capped: boolean }): Run | null => {
  const { commits, capped } = answer;
  if (commits.length < 2) return null;
  if (commits[0].oid !== anchor && commits[commits.length - 1].oid !== anchor) return null;
  return { anchor, commits, capped };
};

/** Whether the anchor is the newest end (the far end is below it). */
const anchorOnTop = (run: Run) => run.commits[0].oid === run.anchor;

/** The end that is not the anchor. */
export const far = (run: Run): RunCommit => (anchorOnTop(run) ? oldest(run) : run.commits[0]);

/** The run's oldest commit, whichever end the anchor is: where an interactive rebase of the run starts. */
export const oldest = (run: Run): RunCommit => run.commits[run.commits.length - 1];

/** The ids, newest first. */
export const idsOf = (run: Run): string[] => run.commits.map((c) => c.oid);

/** The far end back by one commit; null when only the anchor is left. Never capped. */
export const shorter = (run: Run): Run | null => {
  if (run.commits.length <= 2) return null;
  const commits = anchorOnTop(run) ? run.commits.slice(0, -1) : run.commits.slice(1);
  return { anchor: run.anchor, commits, capped: false };
};

/** The same anchor and ids, in order; rows are not compared. */
export const sameRun = (a: Run | null, b: Run | null): boolean => {
  if (a === null || b === null) return a === b;
  if (a.anchor !== b.anchor || a.commits.length !== b.commits.length) return false;
  return a.commits.every((c, i) => c.oid === b.commits[i].oid);
};

/** Whether any commit of the run is a merge: cherry-picking or rebasing the run is then offered disabled. */
export const holdsMerge = (run: Run): boolean => run.commits.some((c) => c.is_merge);

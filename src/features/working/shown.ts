/**
 * Whether the working row pinned above the graph is in the layout, and when the selection
 * leaves the working changes for HEAD's commit by itself. Pure: the
 * workspace feeds it the status, the drag, the selection and the moment, and holds the
 * answer while a menu is open (`useWorkingRow`).
 */

/** What decides whether the working row shows, as the workspace knows it now. */
export type RowFacts = {
  /** The first status has been read. */
  statusRead: boolean;
  /** Unstaged (untracked included), staged and conflicted entries, together. */
  files: number;
  /** A merge, rebase, cherry-pick or revert has stopped. */
  operation: boolean;
  /** Something is dragged that could be dropped on the row. */
  dragOffers: boolean;
  /** No commit is selected: the working changes are what the right side shows. */
  nothingSelected: boolean;
};

/**
 * A moment at which the selection may leave the working changes for HEAD's commit. At
 * `dropped` the graph has dropped the selected commit, no longer in the history (a reset, a
 * rebase, an amend outside the app), and nobody asked for the working changes: the facts are
 * those once the drop has taken the selection away.
 */
export type LeaveMoment = "firstStatus" | "becameClean" | "committed" | "dropped";

/** The four leave moments, for a check of a moment given as any string. */
const MOMENTS: ReadonlySet<string> = new Set<LeaveMoment>(["firstStatus", "becameClean", "committed", "dropped"]);

/** Whether the row is in the layout: the first status read, and any of files, an operation, a drag that offers the row, no commit selected. */
export function rowShown(f: RowFacts): boolean {
  return f.statusRead && (f.files > 0 || f.operation || f.dragOffers || f.nothingSelected);
}

/** Clean, idle and nothing selected, after the first status: the working changes have nothing to say. */
export function atRest(f: RowFacts): boolean {
  return f.statusRead && f.files === 0 && !f.operation && f.nothingSelected;
}

/** Whether the selection leaves the working changes for HEAD's commit now: clean, idle, nothing selected, a HEAD commit exists, and `moment` is one of the four. */
export function leavesForHead(f: RowFacts, moment: LeaveMoment, headOid: string | null): boolean {
  return MOMENTS.has(moment) && headOid !== null && atRest(f);
}

/**
 * Whether the working row pinned above the graph is in the layout, and when the selection
 * leaves the working changes for HEAD's commit by itself (spec, Part 4). Pure: the
 * workspace feeds it the status, the drag, the selection and the moment, and holds the
 * answer while a menu is open (`useWorkingRow`).
 */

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

/** A moment at which the selection may leave the working changes for HEAD's commit. */
export type LeaveMoment = "firstStatus" | "becameClean" | "committed";

const MOMENTS: ReadonlySet<string> = new Set<LeaveMoment>(["firstStatus", "becameClean", "committed"]);

/** The spec's Part 4 rule: the first status read, and any of files, an operation, a drag that offers the row, no commit selected. */
export function rowShown(f: RowFacts): boolean {
  return f.statusRead && (f.files > 0 || f.operation || f.dragOffers || f.nothingSelected);
}

/** Clean, idle and nothing selected, after the first status: the working changes have nothing to say. */
export function atRest(f: RowFacts): boolean {
  return f.statusRead && f.files === 0 && !f.operation && f.nothingSelected;
}

/** Whether the selection leaves the working changes for HEAD's commit now: clean, idle, nothing selected, a HEAD commit exists, and `moment` is one of the three. */
export function leavesForHead(f: RowFacts, moment: LeaveMoment, headOid: string | null): boolean {
  return MOMENTS.has(moment) && headOid !== null && atRest(f);
}

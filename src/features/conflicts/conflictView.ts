/**
 * The conflict editor's view, `Text` or `Side by side`: the person's last choice, kept
 * for the session (while the app runs) for every conflicted file.
 */
export type ConflictView = "text" | "side";

/** The last view chosen; `Text` until the person picks another. */
let chosen: ConflictView = "text";

/** The view a conflict editor opens in (read by `ConflictWorkbench.tsx`). */
export function conflictView(): ConflictView {
  return chosen;
}

/** Records the person's choice of view, for the next editor opened. */
export function setConflictView(view: ConflictView): void {
  chosen = view;
}

/** Tests only. */
export function resetConflictView(): void {
  chosen = "text";
}

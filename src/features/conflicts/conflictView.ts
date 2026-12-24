/**
 * The conflict editor's view, `Text` or `Side by side`: the person's last choice, kept
 * for the session (while the app runs) for every conflicted file.
 */
export type ConflictView = "text" | "side";

let chosen: ConflictView = "text";

export function conflictView(): ConflictView {
  return chosen;
}

export function setConflictView(view: ConflictView): void {
  chosen = view;
}

/** Tests only. */
export function resetConflictView(): void {
  chosen = "text";
}

/**
 * The active tab's references, the read the status bar shows. Nothing is read here: the
 * workspace reads them when its tab is shown and on each change to them, and gives each read
 * it takes (`takeActiveRefs`), so one read serves the workspace, the header and the status
 * bar. A store outside React, so a read renders the status bar only, not the whole app. A
 * read for a tab that is no longer the active one is not shown (`useActiveRefs`).
 */
import { useSyncExternalStore } from "react";
import type { Refs_Serialize, RepoId } from "../../ipc/bindings";

/** A references read and the tab it is of. */
export type ActiveRefs = { id: RepoId; refs: Refs_Serialize };

/** The newest read taken: one object per read, the same until the next. */
let now: ActiveRefs | null = null;
/** What follows the reads taken (`subscribeActiveRefs`). */
const listeners = new Set<() => void>();

/** Holds `next` and tells every follower. */
function set(next: ActiveRefs | null) {
  now = next;
  for (const l of [...listeners]) l();
}

/** Takes read `refs` of tab `id`. */
export function takeActiveRefs(id: RepoId, refs: Refs_Serialize): void {
  set({ id, refs });
}

/** The newest read taken, of whichever tab; null before the first. */
export function activeRefs(): ActiveRefs | null {
  return now;
}

/** Calls `cb` on each read taken (and when the read held is forgotten); returns the function that stops it. */
export function subscribeActiveRefs(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Forgets the read held (the app is gone). */
export function forgetActiveRefs(): void {
  if (now !== null) set(null);
}

/** The newest read when it is of tab `activeId`, else null; re-renders on each read. */
export function useActiveRefs(activeId: RepoId | null): ActiveRefs | null {
  const read = useSyncExternalStore(subscribeActiveRefs, activeRefs);
  return read !== null && read.id === activeId ? read : null;
}

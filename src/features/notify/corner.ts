/**
 * The bottom-right corner's column (`Toasts` draws it): notification cards on top, then a
 * place for the progress toast under them, so the two stacks share one column and never
 * overlap. The progress toast puts itself in that place while it is in the corner; with no
 * column mounted (a test that draws it alone) it keeps its own position.
 */
import { useSyncExternalStore } from "react";

/** The place's element while the corner's column is mounted, else null. */
let slot: HTMLElement | null = null;
/** The renders following the place (`useCornerSlot`). */
const listeners = new Set<() => void>();

/** Called with the place's element when it mounts, and with null when it goes. */
export function setCornerSlot(el: HTMLElement | null): void {
  if (el === slot) return;
  slot = el;
  for (const l of [...listeners]) l();
}

/** Adds a listener for `useSyncExternalStore`; returns the function that removes it. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** The progress toast's place in the corner's column, or null when there is none. */
export function useCornerSlot(): HTMLElement | null {
  return useSyncExternalStore(subscribe, () => slot);
}

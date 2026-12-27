/**
 * Whether blame is on, per repository: one switch for every diff the repository's
 * workspace shows (the commit details' and the working changes'), turned by the diff
 * bar's Blame button and the palette's `Blame: <open file>`. Kept while the app runs;
 * a new repository starts with blame off.
 *
 * Also the numbers the interface gives the core's reads that run Git (`ask`), which a
 * cancel names so it can never stop a newer request than the one it means.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";

/** The repositories whose diffs show blame. */
const on = new Set<number>();
/** Who follows the switches. */
const listeners = new Set<() => void>();
/** The last number handed out by `nextReadAsk`. */
let lastAsk = 0;

/** Whether repository `id`'s diffs show blame. */
export function blameOn(id: RepoId): boolean {
  return on.has(id);
}

/** Turns blame on or off for repository `id`'s diffs. */
export function setBlameOn(id: RepoId, value: boolean): void {
  if (on.has(id) === value) return;
  if (value) on.add(id);
  else on.delete(id);
  for (const l of [...listeners]) l();
}

/** Turns blame over for repository `id`'s diffs. */
export function toggleBlame(id: RepoId): void {
  setBlameOn(id, !blameOn(id));
}

/** Follows the switches; returns the function that stops. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Whether repository `id`'s diffs show blame, re-rendering when it changes. */
export function useBlameOn(id: RepoId | null): boolean {
  return useSyncExternalStore(subscribe, () => (id === null ? false : on.has(id)));
}

/** A number for a read request, new each call (wrapping well below 2^32). */
export function nextReadAsk(): number {
  lastAsk = (lastAsk % 0x7fff_ffff) + 1;
  return lastAsk;
}

/**
 * Automatic conflict resolution, the part on the first screen: kept small, since the
 * work and the views are in `autoResolve.tsx`, loaded on first use (when an operation
 * the app ran stops with conflicts, or the conflict view is shown).
 *
 * - The files of each repository resolved automatically and not yet accepted, as the
 *   core last said (`conflict_auto_resolved`, read by the conflict view), so the
 *   conflict list can mark them and the conflict editor can show what was kept.
 * - `afterStop`: the one place an operation the app ran tells that it stopped with
 *   conflicts (`gatedWrite`, on a write that answered `Conflicts`, through `onConflictStop`). Never at launch, never
 *   when a repository opens in a conflicted state, never for an operation started outside
 *   the app: those only show the button `Resolve automatically`.
 */
import { lazy, useSyncExternalStore, type ComponentType } from "react";
import type { AutoResolved_Serialize, RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onConflictStop } from "../layout/gatedWrite";
import { notifyError } from "../oplog/Notice";

export type AutoFiles = readonly AutoResolved_Serialize[];

const NONE: AutoFiles = [];
const files = new Map<RepoId, AutoFiles>();
const listeners = new Set<() => void>();

/** The files of `repoId` resolved automatically and not accepted, as last read. */
export function autoResolvedNow(repoId: RepoId): AutoFiles {
  return files.get(repoId) ?? NONE;
}

export function setAutoResolved(repoId: RepoId, next: AutoFiles): void {
  if (next.length === 0 && !files.has(repoId)) return;
  if (next.length === 0) files.delete(repoId);
  else files.set(repoId, next);
  for (const l of [...listeners]) l();
}

/** `autoResolvedNow`, rendering on each change. */
export function useAutoResolved(repoId: RepoId): AutoFiles {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => autoResolvedNow(repoId),
  );
}

/** The work and the views, loaded once, on first use. */
export const loadAuto = () => import("./autoResolve");

/** A part rendered only once loaded; a failed load is told, and the part shows nothing. */
function part<P extends object>(pick: (m: Awaited<ReturnType<typeof loadAuto>>) => ComponentType<P>) {
  return lazy(() =>
    loadAuto().then(
      (m) => ({ default: pick(m) }),
      (e) => {
        notifyError(toCoreError(e));
        return { default: () => null };
      },
    ),
  );
}

/** The banner's part and the conflict editor's part. */
export const LazyAutoBanner = part((m) => m.AutoBanner);
export const LazyAutoPanel = part((m) => m.AutoPanel);

/** An operation the app ran in `repoId` stopped with conflicts. A failed load is told. */
export function afterStop(repoId: RepoId): void {
  loadAuto().then(
    (m) => m.afterStop(repoId),
    (e) => notifyError(toCoreError(e)),
  );
}

// Loaded with the first screen (the conflict banner, the working changes import it), so set
// before any write can stop. Kept out of `gatedWrite.ts`'s chunk, which would otherwise carry
// the loader of this module's lazy part.
onConflictStop(afterStop);

/** Tests only. */
export function clearAutoResolved(): void {
  files.clear();
  for (const l of [...listeners]) l();
}

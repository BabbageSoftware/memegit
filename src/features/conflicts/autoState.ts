/**
 * Automatic conflict resolution, the part on the first screen: kept small, since the
 * work and the views are in `autoResolve.tsx`, loaded on first use (when a write of the
 * app answers `Conflicts`, or the conflict banner shows a stop with conflicts, or the
 * conflict editor opens a file resolved automatically).
 *
 * - The files of each repository resolved automatically and not yet accepted, as the
 *   core last said (`conflict_auto_resolved`, read by `autoResolve.tsx`), so the
 *   conflict list can mark them and the conflict editor can show what was kept.
 * - `afterStop`: the one place a write of the app tells that it stopped with conflicts
 *   (`gatedWrite`, on a write that answered `Conflicts`, through `onConflictStop`). Not at
 *   launch, not when a repository opens in a conflicted state, not when an operation run
 *   in a terminal stops (a Continue or Skip of it from the app that stops again does
 *   tell): those only show the button `Resolve automatically`. A stash applied with
 *   conflicts tells too; a run started then is refused by the core, and that refusal is
 *   not shown.
 */
import { Suspense, createElement, lazy, useState, useSyncExternalStore, type ComponentType } from "react";
import type { AutoResolved_Serialize, RepoId } from "../../ipc/bindings";
import { onConflictStop } from "../layout/gatedWrite";
import { notifyError } from "../oplog/Notice";

/** A repository's files resolved automatically and not accepted, as the core listed them. */
export type AutoFiles = readonly AutoResolved_Serialize[];

/** The one empty list, so a repository with none gives the same value on every read. */
const NONE: AutoFiles = [];
/** Each repository's list; a repository with none has no entry. */
const files = new Map<RepoId, AutoFiles>();
/** The components following any repository's list (`useAutoResolved`). */
const listeners = new Set<() => void>();

/** The files of `repoId` resolved automatically and not accepted, as last read. */
export function autoResolvedNow(repoId: RepoId): AutoFiles {
  return files.get(repoId) ?? NONE;
}

/** Keeps `next` as `repoId`'s list (an empty one drops the entry) and tells the followers. */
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

/** What `autoResolve.tsx` exports, as the lazy load gives it. */
type AutoModule = typeof import("./autoResolve");

/** The words of a failed load of the work and the views. */
const LOAD_FAILED = "The conflict tools could not be loaded.";

/** How the module is loaded: a dynamic import, replaced by tests. */
let importer: () => Promise<AutoModule> = () => import("./autoResolve");
/** The load under way or done; cleared when it fails, so the next need loads again. */
let loading: Promise<AutoModule> | null = null;

/**
 * The work and the views, loaded on first use. A failed load is told once, in the app's
 * words, and the next need starts a fresh load (like `layout/lazyDialog.tsx`).
 */
export function loadAuto(): Promise<AutoModule> {
  if (loading) return loading;
  const mine = importer();
  loading = mine;
  mine.catch((e: unknown) => {
    if (loading === mine) loading = null;
    notifyError({ kind: "Internal", message: LOAD_FAILED, detail: String(e) });
  });
  return mine;
}

/** Each part's start over with nothing loaded (tests only). */
const remakes: (() => void)[] = [];

/**
 * A part rendered only once loaded. After a failed load (told by `loadAuto`) it shows
 * nothing, and its next render loads again: `lazy` keeps a failure for good, so a fresh one
 * takes its place.
 */
function part<P extends object>(pick: (m: AutoModule) => ComponentType<P>): ComponentType<P> {
  const make = () =>
    lazy(() =>
      loadAuto().then(
        (m) => ({ default: pick(m) }),
        () => {
          current = make();
          return { default: () => null };
        },
      ),
    );
  let current = make();
  remakes.push(() => (current = make()));
  return function Part(props: P) {
    // Taken once per mount (kept by the boundary inside, so the mount is not thrown away
    // while loading): a failed load stays failed here, with no load again on each render,
    // and the next mount, the next need, takes the fresh one.
    const [mine] = useState(() => current);
    return createElement(Suspense, { fallback: null }, createElement(mine, props));
  };
}

/** The banner's part (`AutoBanner`), rendered by `ConflictBanner.tsx`. */
export const LazyAutoBanner = part((m) => m.AutoBanner);
/** The conflict editor's part (`AutoPanel`), rendered by `ConflictEditor.tsx` for a file resolved automatically. */
export const LazyAutoPanel = part((m) => m.AutoPanel);

/** An operation the app ran in `repoId` stopped with conflicts. A failed load is told by `loadAuto`. */
export function afterStop(repoId: RepoId): void {
  loadAuto().then(
    (m) => m.afterStop(repoId),
    () => {},
  );
}

// Loaded with the first screen (the conflict banner, the working changes import it), so set
// before any write can stop. Kept out of `gatedWrite.ts`'s chunk, which would otherwise carry
// the loader of this module's lazy part.
onConflictStop(afterStop);

/** Tests only: loads through `load` from now on, with no load kept. */
export function setAutoImportForTests(load: () => Promise<AutoModule>): void {
  importer = load;
  loading = null;
  for (const remake of remakes) remake();
}

/** Tests only. */
export function clearAutoResolved(): void {
  files.clear();
  for (const l of [...listeners]) l();
}

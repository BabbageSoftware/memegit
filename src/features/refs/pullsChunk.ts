/**
 * The one door to the pull requests' section code (`pulls/PullsSection.tsx`: its lines'
 * pieces, menus and chooser). The panel loads it the first time the references name a home
 * on GitHub (`pullsHome`), as its own chunk, never at launch. As in
 * `terminal/xtermChunk.ts`, a failed load is not kept: the next home tries again. A failed
 * load is told here, once, with `PULLS_NOT_LOADED`.
 */
import { notifyError } from "../oplog/Notice";

/** The section's module, as a type only: naming it loads nothing. */
type PullsModule = typeof import("../pulls/PullsSection");

/** The section's code once loaded; null before, and after a failed load. */
let pullsModule: PullsModule | null = null;
/** The load on its way or done, shared by every panel; null before the first and after a failure. */
let pullsLoading: Promise<PullsModule> | null = null;

/** The section's code, if it is in already. */
export function loadedPulls(): PullsModule | null {
  return pullsModule;
}

/** Loads the section's code, once. */
export function loadPulls(): Promise<PullsModule> {
  pullsLoading ??= import("../pulls/PullsSection").then(
    (m) => (pullsModule = m),
    (e) => {
      pullsLoading = null;
      // Told here, once per failed load, however many panels waited on it.
      notifyError({ kind: "Internal", message: PULLS_NOT_LOADED, detail: String(e) });
      throw e;
    },
  );
  return pullsLoading;
}

/** The sentence told when the code does not load. */
export const PULLS_NOT_LOADED = "The pull requests could not be loaded.";

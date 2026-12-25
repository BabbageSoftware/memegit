/**
 * The one door to CodeMirror. `DiffEditor.tsx` is the only file that imports it (with
 * the files only it imports); this module loads `chunk.ts` on first use, as its own
 * chunk, and hands out its parts through `React.lazy`: the read-only diff editor and the
 * conflict editor's workbench (its text block by block, its part of the bar and its
 * side-by-side view). Nothing here loads CodeMirror until an editor is shown.
 */
import { lazy } from "react";

/** The editors' module, as a type only: naming it loads nothing. */
type EditorModule = typeof import("./chunk");

/** The editors' code once loaded; null before. */
let editorModule: EditorModule | null = null;
/** The load on its way or done, shared by every editor; null before the first and after a failure. */
let editorLoading: Promise<EditorModule> | null = null;

/** The editors' code, if it is in already. */
export function loadedEditor(): EditorModule | null {
  return editorModule;
}

/** Loads the editors' code, once. */
export function loadEditor(): Promise<EditorModule> {
  editorLoading ??= import("./chunk").then(
    (m) => (editorModule = m),
    (e) => {
      editorLoading = null; // a later editor tries again
      throw e;
    },
  );
  return editorLoading;
}

/**
 * One of the module's components through `React.lazy`, rendered only once the code is
 * in. Its loader then hands the component over synchronously, so the editor never
 * suspends: React holds back revealing suspended content for up to 300 ms after a
 * fallback, which would delay every first editor by that much.
 */
function lazyPart<P>(pick: (m: EditorModule) => React.ComponentType<P>) {
  return lazy(() => {
    const loaded = editorModule;
    if (!loaded) return loadEditor().then((m) => ({ default: pick(m) }));
    const now: PromiseLike<{ default: React.ComponentType<P> }> = {
      then: (use) => Promise.resolve(use!({ default: pick(loaded) }) as never),
    };
    return now as Promise<{ default: React.ComponentType<P> }>;
  });
}

/** The read-only diff editor, loaded with the chunk. */
export const LazyDiffEditor = lazyPart((m) => m.default);
/** The conflict editor's workbench, loaded with the chunk. */
export const LazyWorkbench = lazyPart((m) => m.ConflictWorkbench);

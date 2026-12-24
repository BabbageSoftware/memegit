/**
 * The one door to CodeMirror. `DiffEditor.tsx` is the only file that imports it (with
 * the files only it imports); this module loads `chunk.ts` on first use, as its own
 * chunk, and hands out its parts through `React.lazy`: the read-only diff editor, the
 * conflict editor's workbench (its text block by block, its part of the bar and its
 * side-by-side view) and its view switch. Nothing here loads CodeMirror until an editor
 * is shown.
 */
import { lazy } from "react";

type EditorModule = typeof import("./chunk");

let editorModule: EditorModule | null = null;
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

export const LazyDiffEditor = lazyPart((m) => m.default);
export const LazyWorkbench = lazyPart((m) => m.ConflictWorkbench);
export const LazyViewSwitch = lazyPart((m) => m.ViewSwitch);

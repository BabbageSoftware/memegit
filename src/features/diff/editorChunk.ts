/**
 * The one door to CodeMirror. `DiffEditor.tsx` is the only file that imports it; this
 * module loads that file on first use, as its own chunk, and hands out its two editors
 * through `React.lazy`: the read-only diff editor and the editable text editor of the
 * conflict editor. Nothing here loads CodeMirror until an editor is shown.
 */
import { lazy } from "react";

type EditorModule = typeof import("./DiffEditor");

let editorModule: EditorModule | null = null;
let editorLoading: Promise<EditorModule> | null = null;

/** The editors' code, if it is in already. */
export function loadedEditor(): EditorModule | null {
  return editorModule;
}

/** Loads the editors' code, once. */
export function loadEditor(): Promise<EditorModule> {
  editorLoading ??= import("./DiffEditor").then(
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
export const LazyTextEditor = lazyPart((m) => m.TextEditor);

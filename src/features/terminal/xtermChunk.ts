/**
 * The one door to xterm.js. `XtermHost.tsx` is the only file that imports it; this
 * module loads that file the first time the terminal panel is shown, as its own chunk,
 * and never before. As in `diff/editorChunk.ts`, the lazy component is rendered only
 * once its code is in, so it never suspends (React holds back suspended content for up
 * to 300 ms after a fallback).
 */
import { lazy } from "react";

/** The module `XtermHost.tsx` exports. */
type XtermModule = typeof import("./XtermHost");

/** The module once loaded; null before. */
let xtermModule: XtermModule | null = null;
/** The load on its way or done; reset to null when it fails, so the next show tries again. */
let xtermLoading: Promise<XtermModule> | null = null;

/** The terminal's code, if it is in already. */
export function loadedXterm(): XtermModule | null {
  return xtermModule;
}

/** Loads the terminal's code, once. */
export function loadXterm(): Promise<XtermModule> {
  xtermLoading ??= import("./XtermHost").then(
    (m) => (xtermModule = m),
    (e) => {
      xtermLoading = null; // showing the panel again tries again
      throw e;
    },
  );
  return xtermLoading;
}

/** `XtermHost` through `React.lazy`; render it only once `loadedXterm()` is set. */
export const LazyXtermHost = lazy(() => {
  const loaded = xtermModule;
  if (!loaded) return loadXterm().then((m) => ({ default: m.default }));
  const now: PromiseLike<{ default: XtermModule["default"] }> = {
    then: (use) => Promise.resolve(use!({ default: loaded.default }) as never),
  };
  return now as Promise<{ default: XtermModule["default"] }>;
});

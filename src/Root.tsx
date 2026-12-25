/**
 * The component above `App`: it marks the first frame for measurement mode (sent on every
 * launch; the core ignores it outside that mode), lets the first background fetch start only
 * after that mark, and loads the dialogs' code in the background once the first graph rows
 * are shown or {@link PREFETCH_WAIT_MS} has passed.
 */
import { useEffect } from "react";
import App from "./App";
import { afterFirstGraphRows, markFirstFrame } from "./measure/measure";
import { autoFetchAfterFirstFrame } from "./features/remotes/autoFetch";
import { prefetchDialogs } from "./features/layout/lazyDialog";

/** How long the dialogs' background load waits for the first graph rows at most. */
const PREFETCH_WAIT_MS = 3000;

/** Set by the first effect run, so StrictMode's second run does not load the dialogs' code again. */
let prefetched = false;

/**
 * Reports the first frame once the first render has committed and been presented. It takes
 * no props and renders `App`.
 */
export function Root() {
  useEffect(() => {
    // Only once the first frame is marked may the first background fetch start.
    markFirstFrame().then(autoFetchAfterFirstFrame);
    // The dialogs' code, in the background once the first frame and the first graph rows are
    // shown, so no first open of a dialog waits on it (once, with the effect run twice).
    if (prefetched) return;
    prefetched = true;
    markFirstFrame()
      .then(() => afterFirstGraphRows(PREFETCH_WAIT_MS))
      .then(prefetchDialogs);
  }, []);
  return <App />;
}

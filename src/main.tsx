import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { markFirstFrame } from "./measure/measure";
import "./styles/theme.css";
import { toCoreError } from "./ipc/errors";
import { notifyError } from "./features/oplog/Notice";
import { startTheme } from "./features/settings/theme";
import { startFastForward } from "./features/settings/fastForward";
import { loadPreviews } from "./features/palette/previews";
import { autoFetchAfterFirstFrame, startAutoFetch } from "./features/remotes/autoFetch";

// The saved theme, following the system when it is System; the graph, the diff editor
// and the terminal re-theme when `data-theme` changes.
startTheme((e) => notifyError(toCoreError(e)));

// Whether a merge fast-forwards, for the merge's preview; the core reads its own copy.
startFastForward((e) => notifyError(toCoreError(e)));

// The core's command templates, for the palette's action rows: asked for once, here.
loadPreviews(notifyError);

// Auto fetch runs in the core: here it hears each repository's fetch status and the one
// failure of a streak, and tells the core when the window is hidden or shown (from the
// first frame on).
startAutoFetch((e) => notifyError(toCoreError(e)));

/** Reports the first frame once the first render has committed and been presented. */
function Root() {
  useEffect(() => {
    markFirstFrame();
    // Only now may the first background fetch start.
    autoFetchAfterFirstFrame();
  }, []);
  return <App />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);

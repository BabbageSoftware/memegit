import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Root } from "./Root";
import "./styles/theme.css";
import { toCoreError } from "./ipc/errors";
import { notifyError } from "./features/oplog/Notice";
import { startTheme } from "./features/settings/theme";
import { startFastForward } from "./features/settings/fastForward";
import { loadPreviews } from "./features/palette/previews";
import { startAutoFetch } from "./features/remotes/autoFetch";
import { startMergeNotRecorded } from "./features/pulls/mergeNotRecorded";

// The saved theme, following the system when it is System; the graph, the diff editor
// and the terminal re-theme when `data-theme` changes.
startTheme((e) => notifyError(toCoreError(e)));

// Whether a merge fast-forwards, for the merge's preview, and the saved pull, for the Pull
// button's tip and the mark in its menu, from one settings read; the core reads its own copy.
startFastForward((e) => notifyError(toCoreError(e)));


// The core's command templates, for the palette's action rows: asked for once, here.
loadPreviews(notifyError);

// Auto fetch runs in the core: here it hears each repository's fetch status and the one
// failure of a streak, and tells the core when the window is hidden or shown (from the
// first frame on).
startAutoFetch((e) => notifyError(toCoreError(e)));

// A merge GitHub made whose step could not be recorded: said at once, under its repository.
startMergeNotRecorded((e) => notifyError(toCoreError(e)));

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);

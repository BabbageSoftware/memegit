/**
 * The interface's entry point. Before the first render it starts the launch's one settings
 * read, the palette's request for the core's command templates (asked again when the
 * palette opens with none held), auto fetch's listening and the listener for merges whose
 * step could not be recorded. Their failures become
 * notices (`notifyError`); a failed settings read is told once, by the theme's reader. Then
 * it renders `Root` inside React's StrictMode, which in development runs each effect twice.
 */
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Root } from "./Root";
import "./styles/theme.css";
import { commands } from "./ipc/bindings";
import { toCoreError } from "./ipc/errors";
import { notifyError } from "./features/oplog/Notice";
import { startTheme } from "./features/settings/theme";
import { startFastForward } from "./features/settings/fastForward";
import { loadPreviews } from "./features/palette/previews";
import { startAutoFetch } from "./features/remotes/autoFetch";
import { startAccessMarks } from "./features/github/access";
import { startMergeNotRecorded } from "./features/pulls/mergeNotRecorded";
import { startSubmodulesLeftBehind } from "./features/changes/submodulesLeftBehind";
import { readUpdateAnswer } from "./features/updates/updates";

/**
 * The launch's one settings read, handed to each reader of it; each keeps its own guard, so a
 * choice made before the read answers wins. A failed read is told once, by the theme's reader.
 */
function startSettings(report: (e: unknown) => void): void {
  const read = commands.settingsGet();
  // The saved theme, following the system when it is System; the graph, the diff editor
  // and the terminal re-theme when `data-theme` changes.
  startTheme(report, read);
  // Whether a merge fast-forwards, for the merge's preview, and the saved pull, for the Pull
  // button's tip and the mark in its menu; the core reads its own copy.
  startFastForward(() => {}, read);
  // Whether the first start's question about updates has been answered.
  readUpdateAnswer(read);
}
startSettings((e) => notifyError(toCoreError(e)));

// The core's command templates, for the palette's action rows: asked for once, here.
loadPreviews(notifyError);

// Auto fetch runs in the core: here it hears each repository's fetch status and the one
// failure of a streak, and tells the core when the window is hidden or shown (from the
// first frame on).
startAutoFetch((e) => notifyError(toCoreError(e)));

// The remotes GitPerseus's GitHub sign-in cannot reach, as the core finds them after a failed
// run: the side panel marks them.
startAccessMarks((e) => notifyError(toCoreError(e)));

// A merge GitHub made whose step could not be recorded: said at once, under its repository.
startMergeNotRecorded((e) => notifyError(toCoreError(e)));

// A step that moved HEAD and left submodules at other commits: said once, as information.
startSubmodulesLeftBehind((e) => notifyError(toCoreError(e)));

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);

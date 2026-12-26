/**
 * The interface's entry point. Before the first render it starts the launch's one settings
 * read, the palette's request for the core's command templates (asked again when the
 * palette opens with none held), auto fetch's listening and the listener for merges whose
 * step could not be recorded. Their failures become
 * notices (`notifyError`); a failed settings read is told once, by the theme's reader.
 * Alongside them it asks the core which system the app runs on (`app_platform`), and the
 * first render waits for that one answer: keys and labels follow it from the first frame.
 * A failed read is told, and the app starts as on macOS. Then it renders `Root` inside
 * React's StrictMode, which in development runs each effect twice.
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
import { startMergeNotRecorded } from "./features/pulls/mergeNotRecorded";
import { installBrowserKeyGuard, setOs } from "./platform";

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
}
startSettings((e) => notifyError(toCoreError(e)));

// The core's command templates, for the palette's action rows: asked for once, here.
loadPreviews(notifyError);

// Auto fetch runs in the core: here it hears each repository's fetch status and the one
// failure of a streak, and tells the core when the window is hidden or shown (from the
// first frame on).
startAutoFetch((e) => notifyError(toCoreError(e)));

// A merge GitHub made whose step could not be recorded: said at once, under its repository.
startMergeNotRecorded((e) => notifyError(toCoreError(e)));

// The system the app runs on, asked after the reads above have started: the first render
// waits for it alone. On Windows the web engine's own keys (reload, print, find) are then
// switched off.
commands
  .appPlatform()
  .then(({ os }) => {
    setOs(os);
    installBrowserKeyGuard();
  })
  .catch((e: unknown) => notifyError(toCoreError(e)))
  .finally(() =>
    createRoot(document.getElementById("root")!).render(
      <StrictMode>
        <Root />
      </StrictMode>,
    ),
  );

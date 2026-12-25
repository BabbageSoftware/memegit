/**
 * Whether the palette is open. It acts on the workspace shown when it opened, so it
 * closes when the active workspace's context changes (another tab, the tab closed, the
 * repository gone); the app's context changing on each render leaves it open. Opened
 * while the active tab's workspace is not shown yet (its check runs), that workspace's
 * context arriving is no change: the palette then acts on it.
 */
import { useSyncExternalStore } from "react";
import { appContext, subscribeContext, workspaceContext, type WorkspaceContext } from "../actions/context";
import { notifyError } from "../oplog/Notice";
import { loadPreviews } from "./previews";

/** Whether the palette is shown now. */
let open = false;
/** The workspace the palette acts on: the one shown when it opened, or the one that arrived for the active tab while it was open. Null while closed. */
let openedOn: WorkspaceContext | null = null;
/** Stops following context changes; held only while the palette is open. */
let stopFollowing: (() => void) | null = null;
/** The renders following `usePaletteOpen`. */
const listeners = new Set<() => void>();

/**
 * Opens or closes the palette and tells the listeners. While open it follows the context:
 * any change of the workspace it acts on closes it, except the active tab's workspace
 * arriving when none was shown at opening (the tab active then); with no workspace before
 * and after, a change of the active tab closes it.
 */
function set(next: boolean) {
  if (open === next) return;
  open = next;
  stopFollowing?.();
  stopFollowing = null;
  if (open) {
    openedOn = workspaceContext();
    const tab = appContext()?.activeId ?? null;
    stopFollowing = subscribeContext(() => {
      const now = workspaceContext();
      if (now === openedOn) return;
      if (openedOn === null && now === null) {
        if ((appContext()?.activeId ?? null) !== tab) set(false);
        return;
      }
      if (openedOn === null && now !== null && tab !== null && now.bench.repoId === tab) openedOn = now;
      else set(false);
    });
  } else {
    openedOn = null;
  }
  for (const l of [...listeners]) l();
}

/** Opens the palette; asks for the command templates again if none are held. */
export function openPalette(): void {
  loadPreviews(notifyError);
  set(true);
}

/** Closes the palette; nothing happens when it is closed. */
export function closePalette(): void {
  set(false);
}

/** Whether the palette is open, re-rendering when it opens or closes. */
export function usePaletteOpen(): boolean {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => open,
  );
}

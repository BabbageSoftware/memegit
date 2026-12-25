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

let open = false;
let openedOn: WorkspaceContext | null = null;
let stopFollowing: (() => void) | null = null;
const listeners = new Set<() => void>();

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

export function closePalette(): void {
  set(false);
}

export function usePaletteOpen(): boolean {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => open,
  );
}

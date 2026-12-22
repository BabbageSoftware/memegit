/**
 * Whether the palette is open. It acts on the workspace shown when it opened, so it
 * closes when the active workspace's context changes (another tab, the tab closed, the
 * repository gone); the app's context changing on each render leaves it open.
 */
import { useSyncExternalStore } from "react";
import { subscribeContext, workspaceContext, type WorkspaceContext } from "../actions/context";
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
    stopFollowing = subscribeContext(() => {
      if (workspaceContext() !== openedOn) set(false);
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

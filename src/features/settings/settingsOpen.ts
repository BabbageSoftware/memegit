/**
 * Whether the settings dialog is open, for the layers below it (the terminal must take
 * no key while it is). Kept apart from the dialog, which is a lazy chunk.
 */
import { useSyncExternalStore } from "react";

let open = 0;
const listeners = new Set<() => void>();

function publish() {
  for (const l of [...listeners]) l();
}

/** The dialog has opened; call the returned function when it closes. */
export function settingsOpened(): () => void {
  open++;
  publish();
  let closed = false;
  return () => {
    if (closed) return;
    closed = true;
    open--;
    publish();
  };
}

export function useSettingsOpen(): boolean {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => open > 0,
  );
}

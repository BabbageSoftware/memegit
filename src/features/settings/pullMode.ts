/**
 * The saved pull (`pull_mode` in the core's settings; fast-forward if possible at first):
 * what the Pull button runs, and the entry of its menu marked `(default)`.
 *
 * The core reads its own setting for a pull it is not told the mode of; the interface holds
 * it only to name it in the Pull button's tip and preview and to mark it in the menu. It is
 * changed only once the core has saved a choice (`Default pull` in Settings), and a launch
 * read answered after a choice never undoes it. It is taken at launch from the settings read
 * `startFastForward` is handed (the one `main.tsx` shares with the theme), and again from the
 * read the `General` section makes when Settings opens.
 */
import { useSyncExternalStore } from "react";
import { commands, type PullMode } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

/** The three pulls, in the menu's order, with their entries' words. */
export const PULL_MODES: readonly { mode: PullMode; label: string; words: string }[] = [
  { mode: "FfIfPossible", label: "Pull (fast-forward if possible)", words: "fast-forward if possible" },
  { mode: "FfOnly", label: "Pull (fast-forward only)", words: "fast-forward only" },
  { mode: "Rebase", label: "Pull (rebase)", words: "rebase" },
];

/** `fast-forward if possible`, `fast-forward only` or `rebase`. */
export const pullWords = (mode: PullMode): string => PULL_MODES.find((m) => m.mode === mode)!.words;

/** The saved pull as last read or saved; fast-forward if possible until then. */
let held: PullMode = "FfIfPossible";
/** Increases with each choice, so a read answered late never undoes one. */
let chosen = 0;
/** The renders following the saved pull (`usePullMode`). */
const listeners = new Set<() => void>();

/** Holds `next`, telling the followers only when it changed. */
function set(next: PullMode) {
  if (held === next) return;
  held = next;
  for (const l of [...listeners]) l();
}

/** How many choices have been made: a read of the settings notes it when it starts. */
export function pullModeChoices(): number {
  return chosen;
}

/** Holds `value`, read from the settings by a read started at `since`, unless a choice came after; anything unknown is left alone. */
export function readPullMode(value: PullMode | undefined, since: number): void {
  if (since === chosen && PULL_MODES.some((m) => m.mode === value)) set(value!);
}

/** Saves `next` and holds it once saved. A failure changes nothing and is reported. */
export function choosePullMode(next: PullMode, report: (e: unknown) => void): void {
  const asked = ++chosen;
  commands.settingsSetPullMode(next).then(
    () => {
      if (asked === chosen) set(next);
    },
    (e) => report(toCoreError(e)),
  );
}

/** The saved pull, as last read or saved. */
export function pullMode(): PullMode {
  return held;
}

/** The saved pull, rendering on each change. */
export function usePullMode(): PullMode {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => held,
  );
}

/** Tests only: fast-forward if possible, no choice made. */
export function resetPullModeForTests(): void {
  chosen = 0;
  set("FfIfPossible");
}

/**
 * Whether a merge fast-forwards when it can (`merge_fast_forward` in the core's settings;
 * off by default: every merge makes a merge commit).
 *
 * The core reads its own setting for every merge and every forecast; the interface never
 * passes it with one. What is held here only picks which preview a merge shows, so it is
 * changed only once the core has saved a choice, and a launch read answered after a choice
 * never undoes it. Once a choice is saved, a merge's ghost on screen is asked for again.
 * Until the setting is known (the launch read not answered yet, or failed, and no choice
 * saved), a merge shows no preview: the interface makes no claim about the kind of merge.
 */
import { useSyncExternalStore } from "react";
import { commands, type PreviewKey, type Settings } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { askGhostsAgain } from "../ghost/ghostStore";
import { pullModeChoices, readPullMode } from "./pullMode";

/** Null while not known: nothing read, and nothing chosen. */
let on: boolean | null = null;
/** Increases with each choice, so a read answered late never undoes one. */
let chosen = 0;
/** The renders following the setting (`useFastForward`). */
const listeners = new Set<() => void>();

/** Holds `next`, telling the followers only when it changed. */
function set(next: boolean | null) {
  if (on === next) return;
  on = next;
  for (const l of [...listeners]) l();
}

/**
 * Takes the saved setting at launch from `read` (a settings read; by default one of its own),
 * and in the same read the saved pull (`pullMode.ts`), so the launch makes no read of its own
 * for it; a failure is reported and leaves both as they are.
 */
export function startFastForward(report: (e: unknown) => void, read: Promise<Settings> = commands.settingsGet()): void {
  const since = fastForwardChoices();
  const pullSince = pullModeChoices();
  read.then(
    (s) => {
      readFastForward(s.merge_fast_forward, since);
      readPullMode(s.pull_mode, pullSince);
    },
    (e) => report(toCoreError(e)),
  );
}

/** How many choices have been made: a read of the settings notes it when it starts. */
export function fastForwardChoices(): number {
  return chosen;
}

/** Holds `value`, read from the settings by a read started at `since`, unless a choice came after. */
export function readFastForward(value: boolean, since: number): void {
  if (since === chosen) set(value);
}

/** Saves `next`; holds it and asks a merge's ghost again once saved. A failure changes nothing and is reported. */
export function chooseFastForward(next: boolean, report: (e: unknown) => void): void {
  const asked = ++chosen;
  commands.settingsSetMergeFastForward(next).then(
    () => {
      if (asked !== chosen) return;
      set(next);
      askGhostsAgain("Merge");
    },
    (e) => report(toCoreError(e)),
  );
}

/** The setting, as the core confirmed it (off while not known), rendering on each change. */
export function useFastForward(): boolean {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => on === true,
  );
}

/** The preview of a merge as the core will run it; none while the setting is not known. */
export function mergePreview(): PreviewKey | null {
  return on === null ? null : on ? "MergeFastForward" : "Merge";
}

/** Tests only: no choice made, and the setting off (or `value`; null: not known, as at launch). */
export function resetFastForwardForTests(value: boolean | null = false): void {
  chosen = 0;
  set(value);
}

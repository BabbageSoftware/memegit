/**
 * The busy reason of a repository's write actions, read from its write gate: what the menus,
 * the palette, the drop menu and the toolbar put first in an action's `disabled`. The text
 * is `busyText`'s, so the running write's label is put through `oneLine` here. Other places
 * that name the running write build their own sentence and put the label through `oneLine`
 * themselves, as the gate's busy notice does (`notifyBusy` in `gatedWrite.ts`).
 */
import type { RepoId } from "../../ipc/bindings";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { busyText } from "./types";

/** The reason writes of `repoId` are disabled now, or null; read once, not followed. */
export function busyTitle(repoId: RepoId): string | null {
  return busyText(writeInFlight(repoId));
}

/** The reason writes are disabled now, or null; re-rendering when it changes. */
export function useBusyTitle(repoId: RepoId): string | null {
  return busyText(useWriteInFlight(repoId));
}

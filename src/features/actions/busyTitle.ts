import type { RepoId } from "../../ipc/bindings";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { busyText } from "./types";

/** The reason writes of `repoId` are disabled now, or null. */
export function busyTitle(repoId: RepoId): string | null {
  return busyText(writeInFlight(repoId));
}

/** The reason writes are disabled now, or null; re-rendering when it changes. */
export function useBusyTitle(repoId: RepoId): string | null {
  return busyText(useWriteInFlight(repoId));
}

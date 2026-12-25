import type { RepoId } from "../../ipc/bindings";
import { useWriteInFlight } from "../layout/writeGate";
import { busyText } from "./types";

/** The reason writes are disabled now, or null. */
export function useBusyTitle(repoId: RepoId): string | null {
  return busyText(useWriteInFlight(repoId));
}

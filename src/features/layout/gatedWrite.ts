/**
 * The one way the interface writes to a repository: `runWrite` (the repository's write
 * gate) with the reporting every caller needs.
 *
 * - Refused because another write of the repository runs: nothing is sent, and a notice
 *   says which write is running, so a confirmed action never ends in silence.
 * - Failed: the core's error is shown, unless `handled` takes it. A cancellation the
 *   person asked for is a result, not a failure: it is not shown.
 * - In every case the status is read again (unless `refresh` is false: the caller reads
 *   it itself, with what else it needs).
 *
 * Resolves with the gate's result: null when refused.
 */
import type { CoreError, RepoId } from "../../ipc/bindings";
import { refreshStatus } from "../changes/statusStore";
import { notifyError } from "../oplog/Notice";
import { runWrite, writeInFlight, type WriteResult } from "./writeGate";

export type GatedOptions = {
  /** Takes a failure the caller shows its own way; true when taken. */
  handled?: (e: CoreError) => boolean;
  /** Read the status again afterwards (default true). */
  refresh?: boolean;
};

export function gatedWrite<T>(repoId: RepoId, label: string, op: (opId: string) => Promise<T>, options: GatedOptions = {}): Promise<WriteResult<T> | null> {
  const running = writeInFlight(repoId);
  return runWrite(repoId, label, op).then((r) => {
    if (r === null) {
      notifyError({
        kind: "Busy",
        message: `${running ?? writeInFlight(repoId) ?? "Another change"} is still running. Try again when it has finished.`,
        detail: null,
      });
    } else if (!r.ok && r.error.kind !== "Cancelled" && !options.handled?.(r.error)) notifyError(r.error);
    if (options.refresh !== false) refreshStatus(repoId);
    return r;
  });
}

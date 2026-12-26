/**
 * The way the interface writes to an open repository: `runWrite` (the repository's write
 * gate) with the reporting every caller needs. One caller of `runWrite` reports by itself
 * and so goes around it: the pull request create's push (`pulls/create.ts`).
 *
 * - Refused because another write of the repository runs: nothing is sent, and a notice
 *   says which write is running, so a confirmed action never ends in silence. The same
 *   write again (its label: a fast double click) is refused with no notice: it runs.
 * - Failed: the core's error is shown, unless `handled` takes it. A cancellation the
 *   person asked for is a result, not a failure: it is not shown.
 * - A write that answers `Conflicts` (it stopped with conflicts)
 *   tells `onConflictStop`'s listener: automatic resolution may follow.
 * - In every case the status is read again (unless `refresh` is false: the caller reads
 *   it itself, with what else it needs).
 *
 * Resolves with the gate's result: null when refused.
 *
 * `hold` runs the write as a step of a chain that holds the gate (`holdWrites`): the same
 * path, the same reporting; only who holds the gate differs.
 */
import type { CoreError, RepoId } from "../../ipc/bindings";
import { refreshStatus } from "../changes/statusStore";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { runWrite, writeInFlight, type WriteHold, type WriteResult } from "./writeGate";

/** What a caller of `gatedWrite` may change of its reporting, and the hold it writes under. */
export type GatedOptions = {
  /** Takes a failure the caller shows its own way; true when taken. */
  handled?: (e: CoreError) => boolean;
  /** Read the status again afterwards (default true). */
  refresh?: boolean;
  /** The hold of the chain this write is a step of. */
  hold?: WriteHold;
};

/**
 * Says that `repoId`'s write `running` (else the one in flight now) refused another. The
 * write's label goes into the sentence through `oneLine`: it cannot add lines to the notice.
 */
export function notifyBusy(repoId: RepoId, running: string | null = null): void {
  const label = running ?? writeInFlight(repoId);
  notifyError({
    kind: "Busy",
    message: `${label === null ? "Another change" : oneLine(label)} is still running. Try again when it has finished.`,
    detail: null,
  });
}

/** Told when a write answers `Conflicts` (`conflicts/autoState.ts` sets it when loaded). */
let conflictStop: ((repoId: RepoId) => void) | null = null;

/**
 * Sets the one listener told when a write answers `Conflicts`; a later call replaces it.
 * Set by `conflicts/autoState.ts` when its module is evaluated, with the first screen (the
 * conflict banner and the working changes import it), so before any write can stop.
 */
export function onConflictStop(cb: (repoId: RepoId) => void): void {
  conflictStop = cb;
}

/**
 * Runs `op` through `repoId`'s write gate as the write named `label` (the name the busy
 * notice and the disabled actions show), then reports as the file's opening comment says.
 */
export function gatedWrite<T>(repoId: RepoId, label: string, op: (opId: string) => Promise<T>, options: GatedOptions = {}): Promise<WriteResult<T> | null> {
  const running = writeInFlight(repoId);
  return runWrite(repoId, label, op, options.hold).then((r) => {
    // The same action again (a fast double click) is already running, as the running indicator shows.
    if (r === null) {
      if (running !== label) notifyBusy(repoId, running);
    } else if (!r.ok && r.error.kind !== "Cancelled" && !options.handled?.(r.error)) notifyError(r.error);
    // The write stopped with conflicts: automatic resolution may follow.
    if (r?.ok && r.value === "Conflicts") conflictStop?.(repoId);
    if (options.refresh !== false) refreshStatus(repoId);
    return r;
  });
}

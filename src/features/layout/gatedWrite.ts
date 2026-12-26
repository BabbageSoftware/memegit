/**
 * The way the interface writes to an open repository: `runWrite` (the repository's write
 * gate) with the reporting every caller needs. One caller of `runWrite` reports by itself
 * and so goes around it: the pull request create's push (`pulls/create.ts`).
 *
 * - Refused because another write of the repository runs: nothing is sent and nothing is
 *   queued, and one information notice says which write to wait for (`Wait for “…” to
 *   finish.`, the words of the disabled controls), so an action never ends in silence. A
 *   control is disabled while a write runs; this is the one place that tells the routes
 *   with no control (a shortcut, a double click, a step of a chain) why they did nothing.
 *   The same write again (its label: a fast double click) is refused with no notice: it
 *   runs, as the status bar's running indicator shows.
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
import { busyText } from "../actions/types";
import { notifyError, notifyInfo } from "../oplog/Notice";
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
 * Says, as information, that `repoId`'s write `running` (else the one in flight now) refused
 * another: `Wait for “LABEL” to finish.` The label goes into the sentence through `oneLine`
 * (`busyText`): it cannot add lines to the notice. The same sentence again while it is unread
 * is counted on its card, not added twice.
 */
export function notifyBusy(repoId: RepoId, running: string | null = null): void {
  notifyInfo(`${busyText(running ?? writeInFlight(repoId)) ?? "Wait for another change to finish"}.`);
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

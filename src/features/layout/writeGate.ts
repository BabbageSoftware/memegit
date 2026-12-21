/**
 * One write gate per repository: every part of the interface that changes a repository
 * (the working changes, the reference and commit menus, the toolbar, the conflict banner
 * and editor) sends its command through `runWrite`, so two writes of one repository are
 * never in flight at once from the interface, whichever component started them.
 *
 * While a write runs, `runWrite` refuses another for that repository (resolving `null`,
 * sending nothing), and `useWriteInFlight` gives every component the running write's
 * label, so they disable their write actions and the workspace shows what is running.
 * The gate lives outside React, keyed by repository, so it holds across a tab switch:
 * a rebase still running when its tab is shown again keeps the tab's writes disabled.
 *
 * Every write gets a fresh operation id, handed to `op` to send with its command, so any
 * write can be cancelled (`cancelWrite`, sending `op_cancel`); it then ends as `Cancelled`.
 */
import { useSyncExternalStore } from "react";
import { commands, type CoreError, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

export type WriteResult<T> = { ok: true; value: T } | { ok: false; error: CoreError };

/** The write running in a repository: what it is, its operation id, whether Cancel was asked. */
export type RunningWrite = { label: string; opId: string; cancelling: boolean };

type Gate = { running: RunningWrite | null; listeners: Set<() => void> };

const gates = new Map<RepoId, Gate>();

function gate(repoId: RepoId): Gate {
  let g = gates.get(repoId);
  if (!g) gates.set(repoId, (g = { running: null, listeners: new Set() }));
  return g;
}

function set(g: Gate, running: RunningWrite | null) {
  g.running = running;
  for (const l of [...g.listeners]) l();
}

const subscribe = (repoId: RepoId) => (cb: () => void) => {
  const g = gate(repoId);
  g.listeners.add(cb);
  return () => g.listeners.delete(cb);
};

/** The write running in `repoId`, or null. */
export function runningWrite(repoId: RepoId): RunningWrite | null {
  return gates.get(repoId)?.running ?? null;
}

/** `runningWrite`, re-rendering when it changes. */
export function useRunningWrite(repoId: RepoId): RunningWrite | null {
  return useSyncExternalStore(subscribe(repoId), () => runningWrite(repoId));
}

/**
 * Asks the core to stop the write running in `repoId` (once). The write then ends as
 * `Cancelled`; a failure to ask is passed to `onError`.
 */
export function cancelWrite(repoId: RepoId, onError: (e: unknown) => void = () => {}): void {
  const g = gates.get(repoId);
  const r = g?.running;
  if (!g || !r || r.cancelling) return;
  set(g, { ...r, cancelling: true });
  commands.opCancel(r.opId).then(undefined, onError);
}

/** What is being written to `repoId` now, e.g. "Rebasing onto main"; null when nothing. */
export function writeInFlight(repoId: RepoId): string | null {
  return gates.get(repoId)?.running?.label ?? null;
}

/** `writeInFlight`, re-rendering when it changes. */
export function useWriteInFlight(repoId: RepoId): string | null {
  return useSyncExternalStore(subscribe(repoId), () => writeInFlight(repoId));
}

/**
 * Runs `op` as `repoId`'s one write, described by `label`, unless a write is already
 * running: then nothing is sent and the result is `null`. `op` is given the write's
 * operation id. A rejection becomes `{ ok: false, error }`; reporting it is the caller's
 * choice.
 */
export function runWrite<T>(repoId: RepoId, label: string, op: (opId: string) => Promise<T>): Promise<WriteResult<T> | null> {
  const g = gate(repoId);
  if (g.running !== null) return Promise.resolve(null);
  const opId = crypto.randomUUID();
  set(g, { label, opId, cancelling: false });
  let started: Promise<T>;
  try {
    started = op(opId);
  } catch (e) {
    started = Promise.reject(e);
  }
  return started
    .then(
      (value): WriteResult<T> => ({ ok: true, value }),
      (e): WriteResult<T> => ({ ok: false, error: toCoreError(e) }),
    )
    .finally(() => set(g, null));
}

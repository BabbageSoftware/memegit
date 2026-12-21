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
 */
import { useSyncExternalStore } from "react";
import type { CoreError, RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

export type WriteResult<T> = { ok: true; value: T } | { ok: false; error: CoreError };

type Gate = { label: string | null; listeners: Set<() => void> };

const gates = new Map<RepoId, Gate>();

function gate(repoId: RepoId): Gate {
  let g = gates.get(repoId);
  if (!g) gates.set(repoId, (g = { label: null, listeners: new Set() }));
  return g;
}

function set(g: Gate, label: string | null) {
  g.label = label;
  for (const l of [...g.listeners]) l();
}

/** What is being written to `repoId` now, e.g. "Rebasing onto main"; null when nothing. */
export function writeInFlight(repoId: RepoId): string | null {
  return gates.get(repoId)?.label ?? null;
}

/** `writeInFlight`, re-rendering when it changes. */
export function useWriteInFlight(repoId: RepoId): string | null {
  return useSyncExternalStore(
    (cb) => {
      const g = gate(repoId);
      g.listeners.add(cb);
      return () => g.listeners.delete(cb);
    },
    () => writeInFlight(repoId),
  );
}

/**
 * Runs `op` as `repoId`'s one write, described by `label`, unless a write is already
 * running: then nothing is sent and the result is `null`. A rejection becomes
 * `{ ok: false, error }`; reporting it is the caller's choice.
 */
export function runWrite<T>(repoId: RepoId, label: string, op: () => Promise<T>): Promise<WriteResult<T> | null> {
  const g = gate(repoId);
  if (g.label !== null) return Promise.resolve(null);
  set(g, label);
  let started: Promise<T>;
  try {
    started = op();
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

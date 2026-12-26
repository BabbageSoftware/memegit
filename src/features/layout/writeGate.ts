/**
 * One write gate per repository: every part of the interface that changes a repository
 * (among them the working changes, the reference and commit menus, the toolbar, the
 * conflict banner and editor) sends its command through `runWrite`, so two writes of one repository are
 * never in flight at once from the interface, whichever component started them. What comes
 * before a tab goes without it: the clone, `git init` (`New repository`'s `Local only`) and
 * `On GitHub`'s create from a folder.
 *
 * While a write runs, `runWrite` refuses another for that repository (resolving `null`,
 * sending nothing), and `useWriteInFlight` gives every component the running write's
 * label, so they disable their write actions; `useRunningWrites` gives every repository's,
 * so the status bar's running indicator shows what is running, whichever tab is open.
 * The gate lives outside React, keyed by repository, so it holds across a tab switch:
 * a rebase still running when its tab is shown again keeps the tab's writes disabled.
 *
 * Every write gets a fresh operation id, handed to `op` to send with its command. A write
 * whose command takes the id can be asked to stop (`cancelWrite`, sending `op_cancel`); one
 * the core stops ends as `Cancelled`. The core stops a write only while it waits for the
 * repository's write turn or runs a Git command: a write past those points (dropping an undo
 * step once it has the turn, say) ends as it would have, and so does one whose command takes
 * no id, for which `op_cancel` finds nothing.
 *
 * A chain of writes that must not be split (the steps of a git flow finish) takes one hold
 * of the gate (`holdWrites`) for all of them: each of its writes is passed the hold and runs,
 * any other is refused as busy, from the hold to its `release`. While held, the write in
 * flight is the chain's current step (between two steps, the one that just ended), so the
 * interface stays disabled throughout and a refusal names what is running.
 */
import { useMemo, useSyncExternalStore } from "react";
import { commands, type CoreError, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

/**
 * How a write that was sent ended: its value, or the core's error (a rejection, made a
 * `CoreError`).
 */
export type WriteResult<T> = { ok: true; value: T } | { ok: false; error: CoreError };

/** The write running in a repository: what it is, its operation id, whether Cancel was asked. */
export type RunningWrite = { label: string; opId: string; cancelling: boolean };

/** One hold of a repository's gate for several writes in a row; see `holdWrites`. */
export type WriteHold = {
  /** The repository whose gate is held. */
  readonly repoId: RepoId;
  /** Frees the gate; once only, later calls do nothing. Safe to call from a `finally`. */
  release(): void;
};

/** `ops`: the operation ids the hold has shown as running, its own and each of its writes'. */
type Hold = WriteHold & { inFlight: boolean; ops: Set<string> };

/** One repository's gate: the write in flight, the chain holding it, and who follows it. */
type Gate = { running: RunningWrite | null; hold: Hold | null; listeners: Set<() => void> };

/** Every repository's gate, made on first use and kept for the rest of the run. */
const gates = new Map<RepoId, Gate>();

/** `repoId`'s gate, made empty if it has none yet. */
function gate(repoId: RepoId): Gate {
  let g = gates.get(repoId);
  if (!g) gates.set(repoId, (g = { running: null, hold: null, listeners: new Set() }));
  return g;
}

/** Every repository's write in flight, replaced whole on each change (`useRunningWrites`). */
let everyRunning: ReadonlyMap<RepoId, RunningWrite> = new Map();
/** Who follows every repository's write in flight: the status bar's running indicator. */
const everyListeners = new Set<() => void>();

/** Records `running` as `g`'s write in flight and tells its followers and those of every gate. */
function set(g: Gate, running: RunningWrite | null) {
  g.running = running;
  const next = new Map<RepoId, RunningWrite>();
  for (const [id, other] of gates) if (other.running !== null) next.set(id, other.running);
  everyRunning = next;
  for (const l of [...g.listeners]) l();
  for (const l of [...everyListeners]) l();
}

/** The `useSyncExternalStore` subscribe for every repository's write in flight. */
function subscribeEvery(cb: () => void): () => void {
  everyListeners.add(cb);
  return () => everyListeners.delete(cb);
}

/** The write in flight of every repository that has one, re-rendering when any starts, changes or ends. */
export function useRunningWrites(): ReadonlyMap<RepoId, RunningWrite> {
  return useSyncExternalStore(subscribeEvery, () => everyRunning);
}

/** The `useSyncExternalStore` subscribe for `repoId`'s gate. */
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
  // The same subscribe while the repository is the same: subscribed once, not every render.
  const follow = useMemo(() => subscribe(repoId), [repoId]);
  return useSyncExternalStore(follow, () => runningWrite(repoId));
}

/**
 * Asks the core to stop the write running in `repoId` (once). A write the core stops ends as
 * `Cancelled`; one whose command took no operation id, or that is past the points where the
 * core can stop it, is not stopped. A failure to ask is
 * passed to `onError`. With `opId` (the write a Cancel
 * button was drawn for), only that write, or a later one of the same hold, is stopped:
 * a write that started after it ended is left running. Asked between two writes of a hold,
 * it stops the chain's next write before it is sent (`runWrite` ends it as `Cancelled`).
 */
export function cancelWrite(repoId: RepoId, onError: (e: unknown) => void = () => {}, opId?: string): void {
  const g = gates.get(repoId);
  const r = g?.running;
  if (!g || !r || r.cancelling) return;
  if (opId !== undefined && opId !== r.opId && !(g.hold?.ops.has(opId) ?? false)) return;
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
 * Holds `repoId`'s gate for a chain of writes, shown as `label` until its first write runs:
 * null (nothing held) when a write runs or the gate is held already. Every write of the
 * chain is passed the hold (`runWrite`'s `hold`); every other is refused until `release`.
 */
export function holdWrites(repoId: RepoId, label: string): WriteHold | null {
  const g = gate(repoId);
  if (g.running !== null || g.hold !== null) return null;
  const hold: Hold = {
    repoId,
    inFlight: false,
    ops: new Set(),
    release() {
      if (g.hold !== hold) return;
      g.hold = null;
      // A write of the chain still in flight frees the gate when it ends.
      if (!hold.inFlight) set(g, null);
    },
  };
  g.hold = hold;
  const opId = crypto.randomUUID();
  hold.ops.add(opId);
  set(g, { label, opId, cancelling: false });
  return hold;
}

/**
 * Runs `op` as `repoId`'s one write, described by `label`, unless a write is already
 * running or another chain holds the gate: then nothing is sent and the result is `null`.
 * With `hold` (the gate's current hold, its chain's write) it runs; a Cancel asked between
 * two of the chain's writes cancels the next before it is sent. `op` is given the write's
 * operation id. A rejection becomes `{ ok: false, error }`; reporting it is the caller's
 * choice.
 */
export function runWrite<T>(repoId: RepoId, label: string, op: (opId: string) => Promise<T>, hold?: WriteHold): Promise<WriteResult<T> | null> {
  const g = gate(repoId);
  const mine = hold !== undefined && g.hold === hold && !g.hold.inFlight ? g.hold : null;
  if (mine === null && (g.running !== null || g.hold !== null)) return Promise.resolve(null);
  if (mine !== null && g.running?.cancelling) {
    return Promise.resolve({ ok: false, error: { kind: "Cancelled", message: "Cancelled.", detail: null } });
  }
  const opId = crypto.randomUUID();
  set(g, { label, opId, cancelling: false });
  if (mine !== null) {
    mine.inFlight = true;
    mine.ops.add(opId);
  }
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
    .finally(() => {
      if (mine !== null) mine.inFlight = false;
      // Still held: the step stays the write in flight until the chain's next or its release.
      if (mine === null || g.hold !== mine) set(g, null);
    });
}

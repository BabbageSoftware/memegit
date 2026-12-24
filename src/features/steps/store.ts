/**
 * Each open repository's timeline of steps, read once for everyone who shows it (the
 * operation log panel, the status bar's receipt, the palette, the undo dialog).
 *
 * A repository's steps are read when a reader first asks for them (`useSteps`) and
 * again on every `StepsChanged` for that repository; the core decides everything, the
 * store only holds its newest answer. Reads may overlap: an answer to an older read that
 * arrives after a newer one is dropped. A repository nobody has asked about is never read.
 *
 * `requestUndo` is how Cmd+Z, the panel's Undo button and the palette ask the undo
 * dialog to open, in the repository they act on.
 */
import { useEffect, useSyncExternalStore } from "react";
import {
  commands,
  events,
  type Cover_Serialize,
  type RepoId,
  type StepInfo_Serialize,
  type StepList_Serialize,
  type UndoDone_Serialize,
  type UndoPlan_Serialize,
  type UndoTarget_Serialize,
} from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";

/** The step types as the core sends them, under their plain names. */
export type StepList = StepList_Serialize;
export type StepInfo = StepInfo_Serialize;
export type UndoTarget = UndoTarget_Serialize;
export type UndoPlan = UndoPlan_Serialize;
export type UndoDone = UndoDone_Serialize;
export type Cover = Cover_Serialize;
export type { Block, CannotUndo, CoverRequest, StepKind, UndoLine, UndoState, Wait } from "../../ipc/bindings";

type Entry = {
  list: StepList | null;
  /** The number of the newest read asked for. */
  asked: number;
  /** The number of the read whose answer is held (0: none). */
  applied: number;
  /** Reads asked for and not answered yet. */
  running: number;
};

const entries = new Map<RepoId, Entry>();
const listeners = new Set<() => void>();
let listening = false;

function tell() {
  for (const l of [...listeners]) l();
}

function read(repoId: RepoId, e: Entry) {
  const n = ++e.asked;
  e.running++;
  commands.stepsList(repoId).then(
    (list) => {
      e.running--;
      // An older read answering after a newer one holds an older timeline.
      if (entries.get(repoId) !== e || n <= e.applied) return;
      e.applied = n;
      e.list = list;
      tell();
    },
    (err) => {
      e.running--;
      // A read for a tab that has closed since (its entry dropped) fails quietly.
      if (entries.get(repoId) !== e) return;
      notifyError(toCoreError(err));
    },
  );
}

/** Starts following `StepsChanged`, once: only repositories someone asked about are read again. */
function listen() {
  if (listening) return;
  listening = true;
  events.stepsChanged
    .listen(({ payload }) => {
      const e = entries.get(payload.id);
      if (e) read(payload.id, e);
    })
    .catch((err: unknown) => {
      listening = false;
      console.error("could not listen to a core event", err);
    });
}

/** Reads `repoId`'s steps unless they are held or on their way. */
function want(repoId: RepoId) {
  listen();
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { list: null, asked: 0, applied: 0, running: 0 }));
  if (e.list === null && e.running === 0) read(repoId, e);
}

/** Repository `repoId`'s steps, read when not held and again whenever they change; null before the first answer. */
export function useSteps(repoId: RepoId | null): StepList | null {
  const list = useSyncExternalStore(subscribeSteps, () => (repoId === null ? null : (entries.get(repoId)?.list ?? null)));
  useEffect(() => {
    if (repoId !== null) want(repoId);
  }, [repoId]);
  return list;
}

/**
 * Calls `cb` with `repoId`'s steps whenever a new list is held (read when not held, as
 * `useSteps`), without a render; returns the function that stops.
 */
export function followSteps(repoId: RepoId, cb: (list: StepList) => void): () => void {
  let seen: StepList | null = null;
  const look = () => {
    const list = entries.get(repoId)?.list ?? null;
    if (list === null || list === seen) return;
    seen = list;
    cb(list);
  };
  const stop = subscribeSteps(look);
  want(repoId);
  look();
  return stop;
}

/** What is held now for `repoId`, without asking the core (the palette). */
export function stepsOf(repoId: RepoId): StepList | null {
  return entries.get(repoId)?.list ?? null;
}

/** Tab `repoId` closed: its steps are dropped, and a read still on its way is ignored. */
export function forgetSteps(repoId: RepoId): void {
  if (entries.delete(repoId)) tell();
}

/** Calls `cb` whenever any repository's held steps change. */
export function subscribeSteps(cb: () => void): () => void {
  listeners.add(cb);
  return () => void listeners.delete(cb);
}

const undoRequests = new Set<(repoId: RepoId) => void>();

/** Asks the undo dialog to open for `repoId` (Cmd+Z, the panel's Undo button, the palette). */
export function requestUndo(repoId: RepoId): void {
  for (const cb of [...undoRequests]) cb(repoId);
}

/** Calls `cb` with the repository of every undo request. */
export function onUndoRequest(cb: (repoId: RepoId) => void): () => void {
  undoRequests.add(cb);
  return () => void undoRequests.delete(cb);
}

/** Tests: forgets every held timeline and undo listener; the `StepsChanged` listener stays. */
export function resetStepsForTests(): void {
  entries.clear();
  undoRequests.clear();
  tell();
}

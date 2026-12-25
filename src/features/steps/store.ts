/**
 * Each open repository's timeline of steps, read once for everyone who shows it (the
 * operation log panel, the status bar's receipt, the palette, the undo dialog).
 *
 * A repository's steps are read when a reader first asks for them (`useSteps`) and
 * again on every `StepsChanged` for that repository; the core decides everything, the
 * store only holds its newest answer. Reads may overlap: an answer to an older read that
 * arrives after a newer one is dropped. A repository nobody has asked about is never read.
 * The first read waits until `StepsChanged` is listened for, so a change announced in
 * between is not missed; a failed read is said and tried again once, after a moment.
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
/** One step of a timeline; its title is repository text (shown through `oneLine`). */
export type StepInfo = StepInfo_Serialize;
/** What Cmd+Z means now: a step to undo or finish undoing, nothing, or why it is blocked. */
export type UndoTarget = UndoTarget_Serialize;
/** What an undo would do, as `undo_plan` answers. */
export type UndoPlan = UndoPlan_Serialize;
/** What an undo did, as `undo_run` answers. */
export type UndoDone = UndoDone_Serialize;
/** Whether a write about to run will be undoable, as `undo_cover` answers. */
export type Cover = Cover_Serialize;
export type { Block, CannotUndo, CoverRequest, StepKind, UndoLine, UndoState, Wait } from "../../ipc/bindings";

/** What is held for one repository. */
type Entry = {
  /** The newest answer; null before the first. */
  list: StepList | null;
  /** The number of the newest read asked for. */
  asked: number;
  /** The number of the read whose answer is held (0: none). */
  applied: number;
  /** Reads asked for and not answered yet. */
  running: number;
};

/** How long after a failed read it is tried again (once). */
export const STEPS_RETRY_MS = 1000;

/** Each repository someone asked about, until its tab closes (`forgetSteps`). */
const entries = new Map<RepoId, Entry>();
/** The renders following any repository's steps. */
const listeners = new Set<() => void>();
/** `StepsChanged` is listened for, or the listening is being set up; reset when that fails, so a later ask tries again. */
let listening = false;
/** Whether `StepsChanged` is listened for (or could not be): reads no longer wait. */
let placed = false;
/** Repositories asked about before that: read once it is. */
const waiting = new Set<RepoId>();

/** Tells every listener that some held steps changed. */
function tell() {
  for (const l of [...listeners]) l();
}

/** Reads `repoId`'s steps; a failure is said and, unless this was the retry, tried again. */
function read(repoId: RepoId, e: Entry, retry = false) {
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
      // The retry's failure was said already, by the read it retries.
      if (retry) return;
      notifyError(toCoreError(err));
      setTimeout(() => {
        // Not when the tab closed, or a newer read was asked meanwhile.
        if (entries.get(repoId) === e && n === e.asked) read(repoId, e, true);
      }, STEPS_RETRY_MS);
    },
  );
}

/** Starts following `StepsChanged`, once: only repositories someone asked about are read again. */
function listen() {
  if (listening) return;
  listening = true;
  const start = () => {
    placed = true;
    for (const id of waiting) {
      const e = entries.get(id);
      if (e && e.list === null && e.running === 0) read(id, e);
    }
    waiting.clear();
  };
  events.stepsChanged
    .listen(({ payload }) => {
      const e = entries.get(payload.id);
      if (e) read(payload.id, e);
    })
    .then(start, (err: unknown) => {
      listening = false;
      console.error("could not listen to a core event", err);
      start();
    });
}

/** Reads `repoId`'s steps unless they are held or on their way. */
function want(repoId: RepoId) {
  listen();
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { list: null, asked: 0, applied: 0, running: 0 }));
  if (!placed) waiting.add(repoId);
  else if (e.list === null && e.running === 0) read(repoId, e);
}

/** Repository `repoId`'s steps, read when not held and again whenever they change; null before the first answer. */
export function useSteps(repoId: RepoId | null): StepList | null {
  const list = useSyncExternalStore(subscribeSteps, () => (repoId === null ? null : (entries.get(repoId)?.list ?? null)));
  useEffect(() => {
    if (repoId !== null) want(repoId);
  }, [repoId]);
  return list;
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

/** The callbacks `onUndoRequest` holds. */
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

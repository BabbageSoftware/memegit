/**
 * What the conflict editor knows about a repository's conflicts beyond one editor's
 * life, kept per repository while the app runs:
 *
 * - drafts: unsaved edits of an editor that went away (another file or a commit was
 *   chosen, the tab switched), restored when the file is opened again. A draft is never
 *   written to disk: only Save does that. `base` is the file's text on disk when the
 *   edits were made, so a reopened editor can tell whether the file changed under them.
 * - live edits: the paths whose editor is open now with unsaved edits, so a Skip or
 *   Abort confirmation can name them too.
 * - saved edits: paths saved from the editor and not yet resolved, with the text saved,
 *   so taking a side over them asks first, also after the file was changed further
 *   elsewhere. They go when the operation in progress ends outside the app (the status
 *   shows it going to none: an abort made in a terminal, `operationSeen`), and the editor
 *   does not count them over a file that holds conflict markers again where the saved
 *   text had none (a new conflict).
 * - the stop: a number that changes whenever the person ends or moves on from a stop
 *   (Continue, Skip, Abort) or the repository's conflict state is forgotten. An editor
 *   belongs to the stop it was opened in: the working changes key it by this number
 *   and the operation in progress, so a new stop always opens a new editor, and an
 *   editor closing after its stop ended does not keep its edits as a draft.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";

/** An editor's unsaved edits (`text`) and the file's text on disk when they were made (`base`). */
export type Draft = { base: string; text: string };

/** The kept drafts, by `key`. */
const drafts = new Map<string, Draft>();
/** The paths whose open editor has unsaved edits, by `key`. */
const live = new Set<string>();
/** The text last saved from the editor, by `key`, while the path is not resolved. */
const saved = new Map<string, string>();
/** Each repository's stop number; a repository with none is at stop 0. */
const stops = new Map<RepoId, number>();
/** The components following the stop and operation numbers (`useStopNumber`, `useOperationNumber`). */
const listeners = new Set<() => void>();

/** The key of one repository's path: the id and the path, split by a NUL, which no path holds. */
const key = (repoId: RepoId, path: string) => `${repoId}\u0000${path}`;
/** The start every key of `repoId` shares. */
const prefix = (repoId: RepoId) => `${repoId}\u0000`;
/** The keys among `keys` that belong to `repoId`. */
const ofRepo = (keys: Iterable<string>, repoId: RepoId) => [...keys].filter((k) => k.startsWith(prefix(repoId)));

/** The kept draft of `path`, if its editor went away with unsaved edits. */
export function getDraft(repoId: RepoId, path: string): Draft | undefined {
  return drafts.get(key(repoId, path));
}

/** Keeps `draft` for `path`, replacing any earlier one; it is never written to disk. */
export function setDraft(repoId: RepoId, path: string, draft: Draft): void {
  drafts.set(key(repoId, path), draft);
}

/** Forgets the kept draft of `path`, if any. */
export function dropDraft(repoId: RepoId, path: string): void {
  drafts.delete(key(repoId, path));
}

/** Records whether the open editor of `path` has unsaved edits. */
export function setLiveEdits(repoId: RepoId, path: string, dirty: boolean): void {
  if (dirty) live.add(key(repoId, path));
  else live.delete(key(repoId, path));
}

/** Records that `path` was saved from the editor with `text`, or resolved (`null`). */
export function setSavedEdits(repoId: RepoId, path: string, text: string | null): void {
  if (text !== null) saved.set(key(repoId, path), text);
  else saved.delete(key(repoId, path));
}

/** The text last saved from the editor for `path`, while not resolved; undefined when none. */
export function savedEdits(repoId: RepoId, path: string): string | undefined {
  return saved.get(key(repoId, path));
}

/** The operation in progress of `repoId` as each status was last seen. */
const operations = new Map<RepoId, string | null>();
/** How many operations of `repoId` were seen to end (or give way to another), however ended. */
const ended = new Map<RepoId, number>();

/**
 * A status of `repoId` shows `inProgress` (null: none): when it goes from an operation to
 * none, the operation ended (in a terminal, say) and the saved edits of it go. Going to none
 * or to another operation counts as an end (`operationNumber`).
 */
export function operationSeen(repoId: RepoId, inProgress: string | null): void {
  const was = operations.get(repoId) ?? null;
  operations.set(repoId, inProgress);
  if (was !== null && inProgress === null) for (const k of ofRepo(saved.keys(), repoId)) saved.delete(k);
  if (was !== null && inProgress !== was) {
    ended.set(repoId, operationNumber(repoId) + 1);
    for (const l of [...listeners]) l();
  }
}

/** The number of the operation of `repoId`: a new one after each operation seen to end. */
export function operationNumber(repoId: RepoId): number {
  return ended.get(repoId) ?? 0;
}

/** The paths of `repoId` with unsaved edits: kept drafts and open editors, sorted. */
export function draftPaths(repoId: RepoId): string[] {
  const paths = new Set([...ofRepo(drafts.keys(), repoId), ...ofRepo(live, repoId)].map((k) => k.slice(prefix(repoId).length)));
  return [...paths].sort();
}

/** The paths of `repoId` with a kept draft (open editors not included). */
export function storedDraftPaths(repoId: RepoId): string[] {
  return ofRepo(drafts.keys(), repoId).map((k) => k.slice(prefix(repoId).length));
}

/** The current stop of `repoId`. */
export function stopNumber(repoId: RepoId): number {
  return stops.get(repoId) ?? 0;
}

/** `operationNumber`, re-rendering when it changes. */
export function useOperationNumber(repoId: RepoId): number {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => operationNumber(repoId),
  );
}

/** `stopNumber`, re-rendering when it changes. */
export function useStopNumber(repoId: RepoId): number {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => stopNumber(repoId),
  );
}

/**
 * Forgets every draft, live edit and saved edit of `repoId` and starts a new stop: after
 * a Continue, Skip or Abort succeeds (a Skip or Abort is confirmed first, and the
 * confirmation names the unsaved edits that go), and when the repository's tab closes or
 * its folder goes away.
 */
export function discardAll(repoId: RepoId): void {
  for (const k of ofRepo(live, repoId)) live.delete(k);
  for (const k of ofRepo(saved.keys(), repoId)) saved.delete(k);
  for (const k of ofRepo(drafts.keys(), repoId)) drafts.delete(k);
  stops.set(repoId, stopNumber(repoId) + 1);
  for (const l of [...listeners]) l();
}

/** Forgets the drafts, the live and saved edits and the operations seen (for tests); the stop numbers stay. */
export function clearDrafts(): void {
  drafts.clear();
  live.clear();
  saved.clear();
  operations.clear();
  ended.clear();
}

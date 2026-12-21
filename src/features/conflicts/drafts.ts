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
 * - saved edits: paths saved from the editor and not yet resolved, so taking a side
 *   over them asks first.
 * - the stop: a number that changes whenever the person ends or moves on from a stop
 *   (Continue, Skip, Abort) or the repository's conflict state is forgotten. An editor
 *   belongs to the stop it was opened in: the working changes key it by this number
 *   and the operation in progress, so a new stop always opens a new editor, and an
 *   editor closing after its stop ended does not keep its edits as a draft.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";

export type Draft = { base: string; text: string };

const drafts = new Map<string, Draft>();
const live = new Set<string>();
const saved = new Set<string>();
const stops = new Map<RepoId, number>();
const listeners = new Set<() => void>();

const key = (repoId: RepoId, path: string) => `${repoId}\u0000${path}`;
const prefix = (repoId: RepoId) => `${repoId}\u0000`;
const ofRepo = (keys: Iterable<string>, repoId: RepoId) => [...keys].filter((k) => k.startsWith(prefix(repoId)));

export function getDraft(repoId: RepoId, path: string): Draft | undefined {
  return drafts.get(key(repoId, path));
}

export function setDraft(repoId: RepoId, path: string, draft: Draft): void {
  drafts.set(key(repoId, path), draft);
}

export function dropDraft(repoId: RepoId, path: string): void {
  drafts.delete(key(repoId, path));
}

/** Records whether the open editor of `path` has unsaved edits. */
export function setLiveEdits(repoId: RepoId, path: string, dirty: boolean): void {
  if (dirty) live.add(key(repoId, path));
  else live.delete(key(repoId, path));
}

/** Records that `path` was saved from the editor (`true`) or resolved (`false`). */
export function setSavedEdits(repoId: RepoId, path: string, on: boolean): void {
  if (on) saved.add(key(repoId, path));
  else saved.delete(key(repoId, path));
}

export function hasSavedEdits(repoId: RepoId, path: string): boolean {
  return saved.has(key(repoId, path));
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
 * a Continue, Skip or Abort the person confirmed (having been told which edits go), and
 * when the repository's tab closes or its folder goes away.
 */
export function discardAll(repoId: RepoId): void {
  for (const set of [live, saved]) for (const k of ofRepo(set, repoId)) set.delete(k);
  for (const k of ofRepo(drafts.keys(), repoId)) drafts.delete(k);
  stops.set(repoId, stopNumber(repoId) + 1);
  for (const l of [...listeners]) l();
}

/** Forgets everything (for tests). */
export function clearDrafts(): void {
  drafts.clear();
  live.clear();
  saved.clear();
}

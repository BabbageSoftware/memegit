/**
 * Unsaved edits made in the conflict editor, kept per repository and file while the app
 * runs, so closing the panel, choosing a commit, switching file or tab never loses them
 * silently. A draft is never written to disk: only Save does that. `base` is the file's
 * text on disk when the edits were made, so a reopened editor can tell whether the file
 * changed underneath them.
 */
import type { RepoId } from "../../ipc/bindings";

export type Draft = { base: string; text: string };

const drafts = new Map<string, Draft>();
const key = (repoId: RepoId, path: string) => `${repoId}\u0000${path}`;

export function getDraft(repoId: RepoId, path: string): Draft | undefined {
  return drafts.get(key(repoId, path));
}

export function setDraft(repoId: RepoId, path: string, draft: Draft): void {
  drafts.set(key(repoId, path), draft);
}

export function dropDraft(repoId: RepoId, path: string): void {
  drafts.delete(key(repoId, path));
}

/** The paths of `repoId` that have a draft. */
export function draftPaths(repoId: RepoId): string[] {
  const prefix = `${repoId}\u0000`;
  return [...drafts.keys()].filter((k) => k.startsWith(prefix)).map((k) => k.slice(prefix.length));
}

/** Forgets every draft (for tests). */
export function clearDrafts(): void {
  drafts.clear();
}

const epochs = new Map<RepoId, number>();

/**
 * Drops every draft of `repoId` because the person chose to (an abort or skip they
 * confirmed, having been told). An editor open meanwhile does not keep its edits as a
 * draft when it closes: it compares `discardEpoch` from its opening with the current one.
 */
export function discardAll(repoId: RepoId): void {
  for (const path of draftPaths(repoId)) dropDraft(repoId, path);
  epochs.set(repoId, discardEpoch(repoId) + 1);
}

export function discardEpoch(repoId: RepoId): number {
  return epochs.get(repoId) ?? 0;
}

/**
 * Each repository's folded folders and remote lines in the left panel (`tree.ts` keys),
 * kept outside React so a fold outlives the panel: the panel is mounted again on every
 * switch of tab, and a folder stays folded for as long as the app runs. Nothing is
 * written to disk (the panel's section folds are not either). Folders start open: a key
 * here is folded.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";
import type { FoldKey } from "./tree";

const NONE: ReadonlySet<FoldKey> = Object.freeze(new Set<FoldKey>());

const folds = new Map<RepoId, ReadonlySet<FoldKey>>();
const listeners = new Set<() => void>();

function tell() {
  for (const l of [...listeners]) l();
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => void listeners.delete(cb);
}

/** Repository `repoId`'s folded keys. */
export function foldsOf(repoId: RepoId): ReadonlySet<FoldKey> {
  return folds.get(repoId) ?? NONE;
}

/** Repository `repoId`'s folded keys, following every change. */
export function useFolds(repoId: RepoId): ReadonlySet<FoldKey> {
  return useSyncExternalStore(subscribe, () => foldsOf(repoId));
}

/** Folds `key` in `repoId` when it is open, opens it when it is folded. */
export function toggleFold(repoId: RepoId, key: FoldKey): void {
  const next = new Set(foldsOf(repoId));
  if (!next.delete(key)) next.add(key);
  if (next.size === 0) folds.delete(repoId);
  else folds.set(repoId, next);
  tell();
}

/** Forgets every fold of `repoId` not in `keep` (its folder is gone); tells no one when nothing changes. */
export function forgetFolds(repoId: RepoId, keep: ReadonlySet<FoldKey>): void {
  const now = foldsOf(repoId);
  const next = new Set([...now].filter((k) => keep.has(k)));
  if (next.size === now.size) return;
  if (next.size === 0) folds.delete(repoId);
  else folds.set(repoId, next);
  tell();
}

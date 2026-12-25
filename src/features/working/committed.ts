/**
 * A commit or an amend from the commit box succeeded, with the new commit's id as the core's
 * `commit` answer gives it: the working row's "committed" moment takes HEAD's id from here,
 * so it reads no references. The box tells; the working row of the repository follows.
 * `commit` is the only command that records a Commit or Amend step, and the box its only caller.
 */
import type { RepoId } from "../../ipc/bindings";

/** Each repository's followers of the box's commits; a repository with none has no entry. */
const followers = new Map<RepoId, Set<(oid: string) => void>>();

/** The box's commit or amend in `repoId` succeeded: HEAD is now `oid`. */
export function tellCommitted(repoId: RepoId, oid: string): void {
  for (const f of [...(followers.get(repoId) ?? [])]) f(oid);
}

/** Calls `follower` with each commit's id in `repoId`; returns the function that stops it. */
export function followCommitted(repoId: RepoId, follower: (oid: string) => void): () => void {
  let set = followers.get(repoId);
  if (!set) followers.set(repoId, (set = new Set()));
  set.add(follower);
  return () => {
    set.delete(follower);
    if (set.size === 0 && followers.get(repoId) === set) followers.delete(repoId);
  };
}

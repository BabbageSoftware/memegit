/**
 * The people and labels lists of the Create pull request dialog, kept per repository in
 * memory while it is open, and asked again each time the dialog is opened: a second open
 * shows the last list at once while it is asked again, and the new answer replaces it.
 * Dropped when the repository's tab closes, when the account changes, and when the remote
 * its current branch pushes to, or that remote's address, changes (the pull requests store's `dropPulls`,
 * `refreshAllPulls` and `followPulls`); an answer asked for before a drop is not kept.
 */
import type { RepoId } from "../../ipc/bindings";

/** A list as the core gave it. */
export type KeptList<T> = { readonly entries: T[]; readonly capped: boolean };

/** The two lists kept: people (reviewers and assignees share one) and labels. */
export type ListKind = "people" | "labels";

/** The kept lists, by `slot`; in memory only, for the app's run. */
const kept = new Map<string, KeptList<unknown>>();
/** Counts the drops: an answer asked for before one is not kept. */
let age = 0;

/** The key of one repository's list of one kind in `kept`. */
const slot = (repoId: RepoId, kind: ListKind) => `${repoId}:${kind}`;

/** The drops so far; give it back to `keepList`. */
export function listsAge(): number {
  return age;
}

/** The last list of `kind` kept for `repoId`, if any. */
export function keptList<T>(repoId: RepoId, kind: ListKind): KeptList<T> | undefined {
  return kept.get(slot(repoId, kind)) as KeptList<T> | undefined;
}

/** Keeps `list`, asked for when the drops were `askedAt`, unless one came since. */
export function keepList<T>(repoId: RepoId, kind: ListKind, list: KeptList<T>, askedAt: number): void {
  if (askedAt === age) kept.set(slot(repoId, kind), list);
}

/** Drops the lists kept for `repoId`, or for every repository. */
export function forgetLists(repoId?: RepoId): void {
  age++;
  if (repoId === undefined) kept.clear();
  else for (const kind of ["people", "labels"] as const) kept.delete(slot(repoId, kind));
}

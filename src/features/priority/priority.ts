/**
 * Each open repository's priority branches: the local branch names the person ordered,
 * most significant first. The list is the app's own setting (the core keeps it per
 * repository); this store holds the newest answer for each tab, read by the left panel,
 * the branch menu and the dialog.
 *
 * The workspace reads the list when it mounts and again on every references read (a save
 * makes the app send a references change to every tab of that repository, so a change
 * made in another tab arrives this way). Reads and saves may overlap: an answer to an
 * older read or save that arrives after a newer one is dropped. A save never waits for a
 * running write; its failure is told as the usual notice and leaves the list as it was.
 *
 * A name with no local branch stays on the list and takes no place: `ranked` skips it.
 */
import { useSyncExternalStore } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";

/** The most names a list holds. */
export const MAX_PRIORITY = 16;

const NONE: readonly string[] = Object.freeze([]);

type Entry = {
  list: readonly string[];
  /** The number of the newest read or save asked for. */
  asked: number;
  /** The number of the read or save whose answer is held (0: none). */
  applied: number;
};

const entries = new Map<RepoId, Entry>();
const listeners = new Set<() => void>();

function tell() {
  for (const l of [...listeners]) l();
}

function entryOf(repoId: RepoId): Entry {
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { list: NONE, asked: 0, applied: 0 }));
  return e;
}

/** Asks the core with `ask`; holds its answer unless a newer one is held or the tab went. */
function ask(repoId: RepoId, run: () => Promise<string[]>): Promise<void> {
  const e = entryOf(repoId);
  const n = ++e.asked;
  return run().then(
    (list) => {
      if (entries.get(repoId) !== e || n <= e.applied) return;
      e.applied = n;
      e.list = Object.freeze([...list]);
      tell();
    },
    (err) => {
      // A tab that has closed since (its entry dropped) fails quietly.
      if (entries.get(repoId) !== e) return;
      notifyError(toCoreError(err));
    },
  );
}

/** Repository `repoId`'s list as last read; empty before the first answer. */
export function priorityOf(repoId: RepoId): readonly string[] {
  return entries.get(repoId)?.list ?? NONE;
}

/** Repository `repoId`'s list as last read, following every change. */
export function usePriority(repoId: RepoId): readonly string[] {
  return useSyncExternalStore(subscribe, () => priorityOf(repoId));
}

/** Reads `repoId`'s list from the core. */
export function loadPriority(repoId: RepoId): Promise<void> {
  return ask(repoId, () => commands.priorityBranches(repoId));
}

/** Saves `names` as `repoId`'s whole list and holds it as saved. */
export function setPriority(repoId: RepoId, names: string[]): Promise<void> {
  return ask(repoId, () => commands.priorityBranchesSet(repoId, names));
}

/** Tab `repoId`'s workspace went: its list is dropped, and an answer still on its way is ignored. */
export function forgetPriority(repoId: RepoId): void {
  if (entries.delete(repoId)) tell();
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => void listeners.delete(cb);
}

/** The names on `priority` that are local branches, in list order: a branch's place is its number. */
export function ranked(priority: readonly string[], locals: readonly { name: string }[]): string[] {
  const names = new Set(locals.map((b) => b.name));
  return priority.filter((n) => names.has(n));
}

/** `locals` with the ranked branches first, in list order, then the rest in the order given. */
export function byPriority<T extends { name: string }>(locals: readonly T[], priority: readonly string[]): T[] {
  if (priority.length === 0) return [...locals];
  const place = new Map(priority.map((n, i) => [n, i]));
  const first = locals.filter((b) => place.has(b.name)).sort((a, b) => place.get(a.name)! - place.get(b.name)!);
  return [...first, ...locals.filter((b) => !place.has(b.name))];
}

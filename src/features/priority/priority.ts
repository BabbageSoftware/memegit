/**
 * Each open repository's priority branches: the local branch names the person ordered,
 * most significant first. The list is the app's own setting (the core keeps it per
 * repository); this store holds the newest answer for each tab, read by the left panel,
 * the branch menu and the dialog.
 *
 * The workspace reads the list when it mounts and again on every references read (a save
 * makes the app send a references change to every tab of that repository, so a change
 * made in another tab arrives this way). The list is kept while the tab is open, so a
 * workspace mounted again shows it at once; it is forgotten when the tab closes.
 *
 * A save shows its list at once, so the next press (in the dialog or a branch's menu)
 * builds on it, not on the list before. Reads and saves may overlap: the list the core
 * last confirmed is kept apart; an older answer arriving after a newer one is dropped; the
 * newest ask's answer is shown, and once no ask is running the confirmed list is. A save
 * never waits for a running write; its failure is told as the usual notice, and the list
 * goes back to the one last confirmed.
 *
 * A name with no local branch stays on the list and takes no place: `ranked` skips it.
 */
import { useSyncExternalStore } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";

/** The most names a list holds. */
export const MAX_PRIORITY = 16;

/** No names: one frozen array, so a tab with no list always gives the same value (no render). */
const NONE: readonly string[] = Object.freeze([]);

/** One tab's list: what is shown, what the core confirmed, and the asks counted. */
type Entry = {
  /** What is shown: the newest save's list while it runs, else the confirmed list. */
  list: readonly string[];
  /** The list as the core last confirmed it. */
  confirmed: readonly string[];
  /** The number of the newest read or save asked for. */
  asked: number;
  /** The number of the read or save whose answer is in `confirmed` (0: none). */
  applied: number;
  /** Reads and saves asked for and not answered yet. */
  running: number;
};

/** Each open tab's list; dropped when the tab closes, so an answer after that is ignored. */
const entries = new Map<RepoId, Entry>();
/** What follows the lists (`usePriority`). */
const listeners = new Set<() => void>();

/** Tells every follower that a list changed; a copy is walked, so one may unsubscribe meanwhile. */
function tell() {
  for (const l of [...listeners]) l();
}

/** Whether `a` and `b` hold the same names in the same order. */
function same(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((name, i) => name === b[i]);
}

/** `repoId`'s entry, made when there is none. */
function entryOf(repoId: RepoId): Entry {
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { list: NONE, confirmed: NONE, asked: 0, applied: 0, running: 0 }));
  return e;
}

/**
 * Asks the core with `run`, showing `shown` meanwhile when given (a save). The answer is
 * confirmed unless a newer one is; the newest ask's answer is shown, and once nothing runs
 * the confirmed list is. A list with the same names as the one shown is not shown again:
 * the shown list stays the very same array and no one is told (every references read
 * asks, and nearly every answer is the list already shown). A tab that has closed since
 * (its entry dropped) ignores it all.
 */
function ask(repoId: RepoId, run: () => Promise<string[]>, shown?: readonly string[]): Promise<void> {
  const e = entryOf(repoId);
  const n = ++e.asked;
  e.running++;
  if (shown !== undefined) {
    e.list = Object.freeze([...shown]);
    tell();
  }
  const settle = (answer: readonly string[] | null) => {
    e.running--;
    if (entries.get(repoId) !== e) return false;
    if (answer !== null && n > e.applied) {
      e.applied = n;
      e.confirmed = answer;
    }
    let next = e.list;
    if (e.running === 0) next = e.confirmed;
    else if (n === e.asked) next = answer ?? e.confirmed;
    if (!same(next, e.list)) {
      e.list = next;
      tell();
    }
    return true;
  };
  let call: Promise<string[]>;
  try {
    call = run();
  } catch (err) {
    call = Promise.reject(err);
  }
  return call.then(
    (list) => void settle(Object.freeze([...list])),
    (err) => {
      if (settle(null)) notifyError(toCoreError(err));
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

/** Saves `names` as `repoId`'s whole list: shown at once, then as the core saved it. */
export function setPriority(repoId: RepoId, names: string[]): Promise<void> {
  return ask(repoId, () => commands.priorityBranchesSet(repoId, names), names);
}

/** Tab `repoId` closed: its list is dropped, and an answer still on its way is ignored. */
export function forgetPriority(repoId: RepoId): void {
  if (entries.delete(repoId)) tell();
}

/** Follows every change of any list, for `useSyncExternalStore`; returns the unsubscribe. */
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

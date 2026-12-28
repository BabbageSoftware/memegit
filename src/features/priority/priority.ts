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
 * An entry is a branch name or a pattern (it holds `*` or `?`): `expand` turns the list
 * into the branches it stands for, as the core does for the graph. A name with no local
 * branch stays on the list and takes no place: `ranked` skips it.
 */
import { useSyncExternalStore } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";

/** The most entries a list holds, and the most branches it stands for. */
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

/** Whether list entry `entry` is a pattern: it holds `*` or `?`, which no branch name can. */
export function isPattern(entry: string): boolean {
  return entry.includes("*") || entry.includes("?");
}

/**
 * Whether `pattern` matches the whole of `name`: `*` any run of characters (`/` and the
 * empty run included), `?` exactly one Unicode scalar value (a character outside the Basic
 * Multilingual Plane is one, not two UTF-16 units), anything else itself, case and all.
 * The core's `priority_glob::matches` is the same; both are held to
 * `crates/core/tests/data/priority-glob.json`. Iterative: a mismatch goes back to the last
 * `*` only, so no pattern takes long.
 */
export function matches(pattern: string, name: string): boolean {
  let p = 0;
  let n = 0;
  // The last `*` seen: the place after it in the pattern (-1: none), and where its run ends in the name.
  let after = -1;
  let runEnd = 0;
  while (n < name.length) {
    const c = name.codePointAt(n)!;
    const width = c > 0xffff ? 2 : 1;
    const want = p < pattern.length ? pattern.codePointAt(p)! : -1;
    if (want === 0x2a) {
      p++;
      after = p;
      runEnd = n;
      continue;
    }
    if (want === 0x3f) {
      p++;
      n += width;
      continue;
    }
    if (want === c) {
      p += width;
      n += width;
      continue;
    }
    if (after < 0) return false;
    runEnd += name.codePointAt(runEnd)! > 0xffff ? 2 : 1;
    p = after;
    n = runEnd;
  }
  for (; p < pattern.length; p++) if (pattern[p] !== "*") return false;
  return true;
}

/** One branch of the expanded list: its name, and the pattern that placed it (`null`: placed by its name). */
export type Placed = { name: string; pattern: string | null };

/**
 * The branches list `priority` stands for, most significant first, at most `MAX_PRIORITY`,
 * each with the pattern that placed it. `locals` are the local branches in the order the
 * core gives them, the Local list's order (byte order of the name). A name stands for its
 * branch when it exists; a pattern for every branch it matches that no name on the list
 * names and no earlier pattern took, in `locals` order. The core's `priority_glob::expand`
 * gives the same names.
 */
export function expand(priority: readonly string[], locals: readonly { name: string }[]): Placed[] {
  const names = new Set(locals.map((b) => b.name));
  const exact = new Set(priority.filter((e) => !isPattern(e)));
  const out: Placed[] = [];
  const placed = new Set<string>();
  for (const entry of priority) {
    if (out.length === MAX_PRIORITY) break;
    if (!isPattern(entry)) {
      if (names.has(entry) && !placed.has(entry)) {
        placed.add(entry);
        out.push({ name: entry, pattern: null });
      }
      continue;
    }
    for (const { name } of locals) {
      if (out.length === MAX_PRIORITY) break;
      if (!exact.has(name) && !placed.has(name) && matches(entry, name)) {
        placed.add(name);
        out.push({ name, pattern: entry });
      }
    }
  }
  return out;
}

/**
 * The refusal of a branch added to a list that already stands for 16 branches: it would get
 * no place. The core refuses such an addition with the same sentence.
 */
export const NO_PLACE = "16 branches are priority branches already. Remove a name or a pattern under Priority branches… first.";

/** The last expansion: the list and the branches it was made from, and what it gave. */
let last: { list: readonly string[]; locals: readonly { name: string }[]; placed: readonly Placed[]; names: readonly string[] } | null = null;
/** Expansions made, for the tests that prove the memo holds. */
let made = 0;

/**
 * `expand(priority, locals)`, made once per pair: the menus, the palette's rows and the
 * dialog's renders ask again and again with the same two arrays. Identity is enough: the
 * store's lists are frozen and replaced on every change, and `locals` is the array of one
 * references read, replaced by the next read and never changed in place.
 */
export function placedOf(priority: readonly string[], locals: readonly { name: string }[]): readonly Placed[] {
  return remembered(priority, locals).placed;
}

/** The memo behind `placedOf` and `ranked`. */
function remembered(priority: readonly string[], locals: readonly { name: string }[]) {
  if (last === null || last.list !== priority || last.locals !== locals) {
    made++;
    const placed = Object.freeze(expand(priority, locals));
    last = { list: priority, locals, placed, names: Object.freeze(placed.map((p) => p.name)) };
  }
  return last;
}

/** How many expansions `placedOf` and `ranked` have made: for tests. */
export function expansionsMade(): number {
  return made;
}

/**
 * The branches `priority` stands for, in order: a branch's place is its number. A list of
 * names only is filtered as it always was, with no pattern work.
 */
export function ranked(priority: readonly string[], locals: readonly { name: string }[]): readonly string[] {
  if (!priority.some(isPattern)) {
    const names = new Set(locals.map((b) => b.name));
    return priority.filter((n) => names.has(n));
  }
  return remembered(priority, locals).names;
}

/** `locals` with the branches `priority` stands for first, in its order, then the rest in the order given. */
export function byPriority<T extends { name: string }>(locals: readonly T[], priority: readonly string[]): T[] {
  if (priority.length === 0) return [...locals];
  const order = priority.some(isPattern) ? ranked(priority, locals) : priority;
  const place = new Map(order.map((n, i) => [n, i]));
  const first = locals.filter((b) => place.has(b.name)).sort((a, b) => place.get(a.name)! - place.get(b.name)!);
  return [...first, ...locals.filter((b) => !place.has(b.name))];
}

/**
 * Asks the core whether `pattern` can go on a priority list: `null` when it can, else the
 * reason, a fixed sentence. The dialog shows it at its field, not as a notice.
 */
export async function patternRefusal(pattern: string): Promise<string | null> {
  try {
    await commands.priorityPatternCheck(pattern);
    return null;
  } catch (err) {
    return toCoreError(err).message;
  }
}

/**
 * What the bottom panel shows (§7.8), kept outside React so a notice anywhere can open
 * it on an operation log entry: which member is chosen, whether the panel is collapsed,
 * the log entry to mark, and the entries a link asked for that the log no longer keeps.
 *
 * The members themselves are listed once, in `BottomPanel`.
 */
import { useSyncExternalStore } from "react";

export type Member = "diff" | "oplog";

export type PanelState = {
  member: Member;
  collapsed: boolean;
  /** The operation log entry (`seq`) to mark and scroll to; `null` for none. */
  target: number | null;
  /** Counts the links followed, so following the same one again scrolls to it again. */
  asked: number;
  /** Entries asked for by a link and found missing from the kept log. */
  missing: ReadonlySet<number>;
};

const initial: PanelState = { member: "diff", collapsed: false, target: null, asked: 0, missing: new Set() };
let state = initial;
const listeners = new Set<() => void>();

function set(next: Partial<PanelState>) {
  state = { ...state, ...next };
  for (const l of [...listeners]) l();
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function useBottomPanel(): PanelState {
  return useSyncExternalStore(subscribe, () => state);
}

/** Shows `member`, expanding the panel; a log entry marked before stays marked. */
export function chooseMember(member: Member): void {
  set({ member, collapsed: false });
}

export function setCollapsed(collapsed: boolean): void {
  set({ collapsed });
}

/** Opens the panel on the operation log and marks entry `seq`. */
export function showLogEntry(seq: number): void {
  set({ member: "oplog", collapsed: false, target: seq, asked: state.asked + 1 });
}

/** The `asked` count of the last link the log acted on. */
let handled = 0;

/**
 * The entry of a link followed and not yet acted on, or `null`; taking it marks it acted
 * on, so a log mounted again later (another tab shown) does not act on it again.
 */
export function takeLink(): number | null {
  if (state.target === null || handled === state.asked) return null;
  handled = state.asked;
  return state.target;
}

/** The log no longer keeps entry `seq`: its link says so, and nothing is marked. */
export function entryMissing(seq: number): void {
  if (state.missing.has(seq) && state.target !== seq) return;
  set({ missing: new Set([...state.missing, seq]), target: state.target === seq ? null : state.target });
}

/** Back to the start: the diff, expanded, nothing marked. For tests. */
export function resetBottomPanel(): void {
  handled = 0;
  set(initial);
}

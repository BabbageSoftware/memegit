/**
 * What the bottom panel shows (§7.8), kept outside React so a notice anywhere can open
 * it on an operation log entry or a step: each tab's chosen member, whether the panel is
 * collapsed, the log entry or step to mark, and the entries a link asked for that the log
 * no longer keeps.
 *
 * The member is chosen per tab (`null` is the window with no repository open), so a
 * terminal shown in one tab never starts a shell in another; a tab with no choice shows
 * none, only the strip. A followed log link shows
 * the log in whichever tab is shown, until the person chooses again there: each choice
 * and each link is stamped from one counter, and the newer one wins.
 *
 * The members themselves are listed once, in `BottomPanel`.
 */
import { useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";

export type Member = "terminal" | "oplog";

/** A tab, or `null` for the window with no repository open. */
export type PanelTab = RepoId | null;

/** A step of a repository's timeline. */
export type StepLink = { repo: RepoId; step: number };

/** What a followed link asks the log to show: an entry or a step. */
export type Link = { seq: number } | StepLink;

export type PanelState = {
  /** Each tab's last choice and when it was made. */
  choices: ReadonlyMap<PanelTab, { member: Member; at: number }>;
  /** When a log link was last followed; 0 for never. */
  linkAt: number;
  collapsed: boolean;
  /** The operation log entry (`seq`) to mark and scroll to; `null` for none. */
  target: number | null;
  /** The step to mark and scroll to (the receipt's link); `null` for none. Never set with `target`. */
  step: StepLink | null;
  /** Counts the links followed, so following the same one again scrolls to it again. */
  asked: number;
  /** Entries asked for by a link and found missing from the kept log. */
  missing: ReadonlySet<number>;
};

const initial: PanelState = { choices: new Map(), linkAt: 0, collapsed: false, target: null, step: null, asked: 0, missing: new Set() };
let state = initial;
let clock = 0;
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

/** The member tab `tab` shows (whether or not the panel is collapsed); `null` while none is chosen. */
export function memberOf(s: PanelState, tab: PanelTab): Member | null {
  const choice = s.choices.get(tab);
  if (s.linkAt > (choice?.at ?? 0)) return "oplog";
  return choice?.member ?? null;
}

/** Shows `member` in tab `tab`, expanding the panel; a log entry marked before stays marked. */
export function chooseMember(member: Member, tab: PanelTab): void {
  const choices = new Map(state.choices);
  choices.set(tab, { member, at: ++clock });
  set({ choices, collapsed: false });
}

export function setCollapsed(collapsed: boolean): void {
  set({ collapsed });
}

/** Opens the panel on the operation log and marks entry `seq`. */
export function showLogEntry(seq: number): void {
  set({ linkAt: ++clock, collapsed: false, target: seq, step: null, asked: state.asked + 1 });
}

/** Opens the panel on the operation log with step `step` of `repoId` marked, opened and focused. */
export function showStep(repoId: RepoId, step: number): void {
  set({ linkAt: ++clock, collapsed: false, target: null, step: { repo: repoId, step }, asked: state.asked + 1 });
}

/** The `asked` count of the last link the log acted on. */
let handled = 0;

/**
 * The entry or step of a link followed and not yet acted on, or `null`; taking it marks it
 * acted on, so a log mounted again later (another tab shown) does not act on it again.
 */
export function takeLink(): Link | null {
  if ((state.target === null && state.step === null) || handled === state.asked) return null;
  handled = state.asked;
  return state.target !== null ? { seq: state.target } : state.step;
}

/** The log no longer keeps entry `seq`: its link says so, and nothing is marked. */
export function entryMissing(seq: number): void {
  if (state.missing.has(seq) && state.target !== seq) return;
  set({ missing: new Set([...state.missing, seq]), target: state.target === seq ? null : state.target });
}

/** Forgets tab `tab`'s choice: the tab has closed. */
export function forgetPanel(tab: RepoId): void {
  if (!state.choices.has(tab)) return;
  const choices = new Map(state.choices);
  choices.delete(tab);
  set({ choices });
}

/** Back to the start: nothing chosen, expanded, nothing marked. For tests. */
export function resetBottomPanel(): void {
  handled = 0;
  clock = 0;
  set(initial);
}

/** What the bottom panel shows now, outside React. */
export function bottomPanelState(): PanelState {
  return state;
}

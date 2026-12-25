/**
 * One ghost per repository tab: the forecast asked for by the action about to be chosen,
 * and the core's answer to it. The working row and the graph follow it; menus set it.
 *
 * A new request replaces the old one at once, and only the answer to the latest request
 * is ever told: an answer to a request that is no longer current is dropped. Until the
 * new request is answered, the ghost before it stays current (the row keeps what it
 * showed). `null` clears the ghost at once. While a request stands, a change of the
 * repository's references asks the core again with the same arguments; with no request, a
 * change asks nothing. The listener for changes starts with the first request and is kept
 * while the repository's ghost has followers (the graph, the working row), so passing from
 * item to item of a menu starts and stops none; with no request and no follower, nothing
 * listens. A merge's request is asked again when the fast-forward
 * setting changes (`askGhostsAgain`).
 *
 * A forecast that fails shows no ghost and is not reported (the one stated exception to
 * the interface's error pattern): the action's own error says more if it is chosen.
 */
import { useCallback, useSyncExternalStore } from "react";
import { commands, type Forecast, type ForecastKind, type RepoId } from "../../ipc/bindings";
import { onRepoChanged } from "../../ipc/events";
import type { GhostAsk } from "../actions/types";

/** The ghost shown: the request it answers (`ask`: the action's kind, its revision and its names) and the core's forecast. */
export type Ghost = { ask: GhostAsk; forecast: Forecast };

/** One repository's ghost: the request standing, the ghost told, and who follows it. */
type Entry = {
  /** The request standing; null when none. */
  ask: GhostAsk | null;
  /** The ghost last told; null when none. */
  ghost: Ghost | null;
  /** Counts requests: an answer whose number is not the latest is dropped. */
  asked: number;
  /** The ghost's followers (the graph, the working row). */
  listeners: Set<(ghost: Ghost | null) => void>;
  /** Stops listening for changes; set from the first request while a request stands or anyone follows. */
  stopChanges: (() => void) | null;
};

/** Each repository's ghost; an entry with no request, no ghost and no follower is dropped. */
const entries = new Map<RepoId, Entry>();

/** `repoId`'s entry, made when there is none. */
function entryOf(repoId: RepoId): Entry {
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { ask: null, ghost: null, asked: 0, listeners: new Set(), stopChanges: null }));
  return e;
}

/** Stops listening for changes when no request stands and no one follows; drops an entry that then holds nothing. */
function tidy(repoId: RepoId, e: Entry) {
  if (e.ask !== null || e.listeners.size > 0) return;
  e.stopChanges?.();
  e.stopChanges = null;
  if (e.ghost === null && entries.get(repoId) === e) entries.delete(repoId);
}

/** Tells the followers of `e` its new ghost; nothing when it is the same object. */
function tell(e: Entry, ghost: Ghost | null) {
  if (e.ghost === ghost) return;
  e.ghost = ghost;
  for (const l of [...e.listeners]) l(ghost);
}

/** Asks the core for `ask`'s forecast; only the answer to the latest request is told. */
function request(repoId: RepoId, e: Entry, ask: GhostAsk) {
  const asked = ++e.asked;
  commands.forecast(repoId, ask.kind, ask.rev).then(
    (forecast) => {
      if (e.asked === asked) tell(e, { ask, forecast });
    },
    // Not reported: see the header.
    () => {
      if (e.asked === asked) tell(e, null);
    },
  );
}

/** Asks the core and shows its answer; null clears at once. A newer call wins; a late answer is dropped. */
export function showGhost(repoId: RepoId, ask: GhostAsk | null): void {
  const e = entryOf(repoId);
  e.ask = ask;
  if (ask === null) {
    e.asked++;
    tell(e, null);
    tidy(repoId, e);
    return;
  }
  e.stopChanges ??= onRepoChanged(repoId, (scopes) => {
    if (e.ask !== null && scopes.includes("Refs")) request(repoId, e, e.ask);
  });
  request(repoId, e, ask);
}

/** Asks the core again for every standing request of `kind`, in every tab: its answer depends on a setting that changed. */
export function askGhostsAgain(kind: ForecastKind): void {
  for (const [repoId, e] of entries) if (e.ask?.kind === kind) request(repoId, e, e.ask);
}

/** The ghost of `repoId` now; null when there is none. */
export function currentGhost(repoId: RepoId): Ghost | null {
  return entries.get(repoId)?.ghost ?? null;
}

/** Calls `listener` with every change of `repoId`'s ghost; returns the function that stops it. */
export function subscribeGhost(repoId: RepoId, listener: (ghost: Ghost | null) => void): () => void {
  const e = entryOf(repoId);
  e.listeners.add(listener);
  return () => {
    e.listeners.delete(listener);
    tidy(repoId, e);
  };
}

/** The ghost of `repoId`, rendering on each change. */
export function useGhost(repoId: RepoId): Ghost | null {
  const subscribe = useCallback((changed: () => void) => subscribeGhost(repoId, changed), [repoId]);
  return useSyncExternalStore(subscribe, () => currentGhost(repoId));
}

/**
 * The open pull requests of each repository, for the `PULL REQUESTS` section of the left
 * panel. The core asks GitHub (`prList`, off the main thread, one request);
 * this store only says when to ask, and keeps the last answer in memory for the app's run.
 *
 * What is shown for a repository (`ListShown`): nothing known yet; `hidden` (the core
 * says the repository pull requests belong to is not on GitHub: no section); `connect`
 * (no account, or one that lacks the permission: the one line `Connect to GitHub to see
 * pull requests`); or the list. The core's `Dropped` (an answer to a request it no longer
 * takes) keeps what is shown. A failed request keeps what is shown too. It is reported
 * through the notifications, with the core's sentence (never GitHub's text), only when
 * the person asked: the first show, `Refresh`, a filter change. A refresh nobody asked
 * for (after an operation ends, an automatic fetch, an account change, a changed home)
 * fails quietly, as the chips' store does, so an offline machine is not told at every
 * fetch.
 *
 * The filter (`Mine`, the default, or `All`) is kept per repository for the app's run.
 *
 * Asked, and at no other moment, never on a timer:
 * - when the section is first shown, unfolded, in a repository on GitHub (`startList`);
 *   nothing is asked before, however the panel is drawn;
 * - when the filter changes, and from `Refresh` (`refreshList`);
 * - once started: when a fetch, pull or push run by the person ends (the remote
 *   operations' store), when a fetch ends that the person did not run (the automatic
 *   fetch), when the account changes (a sign-in, or a sign-out seen), and after a pull
 *   request is created or merged (`refreshList`, from the dialogs);
 * - when the remote pull requests belong to, or its address, changes (`followHome`):
 *   what was shown goes at once.
 *
 * A repository whose tab closed is forgotten (`subscribeDropped`): an answer still on its
 * way for it is dropped, and a failure of it is not reported.
 *
 * Each request has a number, per repository: an answer is taken only when it answers the
 * latest request of the same repository, made with the filter in force now, so an older
 * answer never replaces a newer one, and one for another filter or remote is dropped.
 */
import { useCallback, useSyncExternalStore } from "react";
import { commands, type PrFilter, type PullList_Serialize as PullList, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { subscribeFetched } from "../remotes/autoFetch";
import { remoteOps, subscribeOps } from "../remotes/ops";
import { accountSignedOut } from "../github/account";
import { subscribeAccountChanged, subscribeDropped } from "./store";

/**
 * What the section shows for a repository: `unknown` (nothing known yet), `hidden` (not
 * on GitHub: no section), `connect` (no able account: the one line) or `listed` (the
 * core's list).
 */
export type ListShown = { kind: "unknown" } | { kind: "hidden" } | { kind: "connect" } | { kind: "listed"; list: PullList };

/** What the section reads for a repository. */
export type HeldList = { readonly filter: PrFilter; readonly shown: ListShown };

/** Nothing known yet. */
const UNKNOWN: ListShown = { kind: "unknown" };
/** A repository not seen yet: the default filter, nothing known. */
const NONE: HeldList = { filter: "Mine", shown: UNKNOWN };

/** One repository's state in this store. */
type Entry = {
  /** The filter and what is shown. */
  held: HeldList;
  /** Whether the section was shown: only then is anything asked. */
  started: boolean;
  /** The number of the latest request. */
  latest: number;
  /** The remote pull requests belong to and its address, as the references say; undefined until told. */
  home: string | null | undefined;
};

/** Each repository the section started, chose a filter for or told a home, until its tab closes. */
const entries = new Map<RepoId, Entry>();
/** The renders following each repository's list (`useHeldList`). */
const listeners = new Map<RepoId, Set<() => void>>();

/** `repoId`'s entry, made on first use. */
function entry(repoId: RepoId): Entry {
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { held: NONE, started: false, latest: 0, home: undefined }));
  return e;
}

/** Tells the listeners of `repoId` that what is held changed. */
function tell(repoId: RepoId) {
  for (const l of [...(listeners.get(repoId) ?? [])]) l();
}

/** Holds `held` for the repository and tells its listeners. */
function set(repoId: RepoId, e: Entry, held: HeldList) {
  e.held = held;
  tell(repoId);
}

/** Asks for `repoId`'s list; a failure is a notice only when `report` (the person asked). */
function ask(repoId: RepoId, e: Entry, report: boolean) {
  const asked = ++e.latest;
  const filter = e.held.filter;
  const ours = () => entries.get(repoId) === e && e.latest === asked && e.held.filter === filter;
  // A microtask later: never inside a render or an event's handler.
  Promise.resolve()
    .then(() => commands.prList(repoId, filter))
    .then(
      (answer) => {
        // No account signed in: the profile button no longer shows one (told even when
        // this answer is no longer the latest: it is still how the account stands).
        if (answer === "SignIn") accountSignedOut();
        if (!ours() || answer === "Dropped") return;
        const shown: ListShown =
          answer === "NotGithub" ? { kind: "hidden" }
          : answer === "SignIn" || answer === "ConnectAgain" ? { kind: "connect" }
          : { kind: "listed", list: answer.Listed };
        set(repoId, e, { filter, shown });
      },
      (err) => {
        // What is shown stays; an answer for a request no longer the latest says nothing.
        if (report && ours()) notifyError(toCoreError(err));
      },
    );
}

/** The section was shown: the first time, the list is asked for. */
export function startList(repoId: RepoId): void {
  listen();
  const e = entry(repoId);
  if (e.started) return;
  e.started = true;
  ask(repoId, e, true);
}

/**
 * Asks again for `repoId`'s list, if its section was ever shown. `report`: the person
 * asked (`Refresh`), so a failure is a notice; otherwise it fails quietly.
 */
export function refreshList(repoId: RepoId, report = false): void {
  const e = entries.get(repoId);
  if (e?.started) ask(repoId, e, report);
}

/** Shows `filter`'s pull requests for `repoId` from now on, and asks for them. */
export function chooseFilter(repoId: RepoId, filter: PrFilter): void {
  const e = entry(repoId);
  if (e.held.filter === filter) return;
  // What was shown was for the other filter: it goes until the answer comes.
  set(repoId, e, { filter, shown: e.held.shown.kind === "listed" ? UNKNOWN : e.held.shown });
  refreshList(repoId, true);
}

/**
 * The references say the remote pull requests belong to (its name and address) is `home`
 * (null: none on GitHub). A change after the first clears what is shown and asks again.
 */
export function followHome(repoId: RepoId, home: string | null): void {
  const e = entry(repoId);
  if (e.home === home) return;
  const first = e.home === undefined;
  e.home = home;
  if (first) return;
  // Requests made for the old home are not taken.
  e.latest++;
  set(repoId, e, { filter: e.held.filter, shown: UNKNOWN });
  if (home !== null) refreshList(repoId);
}

/** What is held for `repoId` now. */
export function heldList(repoId: RepoId): HeldList {
  return entries.get(repoId)?.held ?? NONE;
}

/** Follows `repoId`'s list; the set is removed with its last listener. */
function subscribe(repoId: RepoId, cb: () => void): () => void {
  let s = listeners.get(repoId);
  if (!s) listeners.set(repoId, (s = new Set()));
  s.add(cb);
  return () => {
    s.delete(cb);
    if (s.size === 0 && listeners.get(repoId) === s) listeners.delete(repoId);
  };
}

/** What is held for `repoId`, rendering on each change. */
export function useHeldList(repoId: RepoId): HeldList {
  const sub = useCallback((cb: () => void) => subscribe(repoId, cb), [repoId]);
  return useSyncExternalStore(sub, () => heldList(repoId));
}

// ---- The ends of fetches, pulls and pushes; the account ----

/** The fetches, pulls and pushes running, by operation id. */
const running = new Map<string, RepoId>();
/** The unsubscribers of the operations, fetch status, account and drops; null until the section is first shown. */
let stops: (() => void)[] | null = null;

/** Notes the fetches, pulls and pushes that run, and asks again (quietly) for each repository one of them ended in. */
function opsChanged() {
  const now = new Set<string>();
  for (const o of remoteOps()) {
    if (o.repoId === null || o.ended !== null || o.kind === "Clone") continue;
    now.add(o.opId);
    running.set(o.opId, o.repoId);
  }
  for (const [opId, repoId] of [...running]) {
    if (now.has(opId)) continue;
    running.delete(opId);
    refreshList(repoId);
  }
}

/** Starts listening, once, when a section is first shown. */
function listen() {
  if (stops) return;
  opsChanged();
  stops = [
    subscribeOps(opsChanged),
    subscribeFetched((repoId, byHand) => {
      // A run of the person's tells its own end, even when this status comes after it.
      if (!byHand && ![...running.values()].includes(repoId)) refreshList(repoId);
    }),
    subscribeAccountChanged(() => {
      for (const repoId of [...entries.keys()]) refreshList(repoId);
    }),
    subscribeDropped((repoId) => {
      if (entries.delete(repoId)) tell(repoId);
    }),
  ];
}

/** Tests only: forgets everything and stops listening. */
export function resetListsForTests(): void {
  stops?.forEach((s) => s());
  stops = null;
  running.clear();
  entries.clear();
  listeners.clear();
}

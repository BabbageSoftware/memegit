/**
 * The open pull requests of each repository's current branch, for the chips after the
 * branch's name. The core asks GitHub (`prRefresh`, off the main thread); this store only
 * says when to ask and keeps the answer.
 *
 * What is held is held for one key: the remote the current branch pushes to (its
 * upstream's remote, else the active remote), that remote's address as the references give
 * it, the current branch's name and its upstream's (`pullsKey`). With no branch (HEAD
 * detached or unborn) or no such remote there is no key: nothing is held and nothing
 * asked. A new key clears what was held at once, so no chip is ever shown for a branch it
 * does not belong to. Each answer says which branch and remote the core read: one that is
 * not the key's (HEAD moved and the references are not read again yet) is dropped.
 *
 * Asked, and at no other moment, never on a timer:
 * - the key is first known for the repository (its tab first shown) or changes (the
 *   current branch, the remote it pushes to or its address): `followPulls`, from the chips;
 * - a fetch, pull or push run by the person ends: the remote operations' store;
 * - a fetch ends that the person did not run (the automatic fetch): the core's
 *   `FetchStatusChanged`, told while no fetch, pull or push of the repository runs (one
 *   that runs tells its own end, so a fetch by hand asks once);
 * - an account signs in: `refreshAllPulls`, from the connect dialog;
 * - an account is seen signed out (Disconnect, or a refused sign-in seen in the GitHub
 *   section): `refreshAllPulls`, from the section, so the chips go at once;
 * - an answer, a create or the entry says the account is no longer able after it was (a
 *   401 met outside Settings): `accountSaid`, the one place that does so;
 * - a list read in the dialog failed: the dialog, so the standing is learned;
 * - a pull request was created or refused as already open: the dialog, through
 *   `refreshPulls` or `setPulls`.
 *
 * Never two requests in flight for one key: one asked for the same key while one runs is
 * not made then, but once more when that one ends (once, however many were asked for), so
 * a moment that lands during a request (a push ending, an "already open" refusal) is not
 * lost. One for a new key is made at once, not held back by the old key's. A late answer
 * for another key, or for a repository dropped, is dropped.
 *
 * Each answer also says how the account stands (`PrAccount`: able, no account, or one
 * that lacks the permission), held once for the app, since the account is one: the
 * entry reads it when a menu or the palette is built, with no call. Null before the
 * first answer, and again from the moment the account changes (`refreshAllPulls`, which
 * a sign-in calls) until an answer asked for since says how it stands; a sign-out seen
 * makes it `SignIn` at once, with or without a repository to ask; an
 * answer asked for before is not taken for it, nor one that does not say (the core reads
 * the account only for a repository on GitHub with a branch). Of answers asked together,
 * the first says how it stands, and a later one only when it finds an able account lost,
 * so a loss met by any repository asks every one again (a loss heard first while it stood
 * unknown asks again, when it ends, each request still on its way). `prEntry`, asked when the
 * entry is chosen, and a create refused as signed out tell it too (`accountSaid`).
 *
 * A failed refresh keeps what is held for the same key and is not reported: an exception,
 * on purpose, to the interface's error pattern (the chip is a convenience; a notice
 * at every failure would be worse than a chip briefly stale). The core takes a 401 through
 * the existing signed-out handling.
 *
 * Nothing here runs at launch: the operations and fetch status are listened to from the
 * first key on, which comes from a references read after the first paint.
 */
import { useCallback, useSyncExternalStore } from "react";
import { commands, type OpenPull, type PrAccount, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { subscribeFetched } from "../remotes/autoFetch";
import { remoteOps, subscribeOps } from "../remotes/ops";
import { pullsRemote } from "../remotes/upstream";
import { forgetLists } from "./lists";
import { accountSignedOut, readAccountIfUnknown } from "../github/account";

/** What is held for a repository: the key it was asked for and its open pull requests, lowest number first. */
export type HeldPulls = { readonly key: string | null; readonly pulls: readonly OpenPull[] };

/** Nothing held: no key, no pull requests. */
const NONE: HeldPulls = { key: null, pulls: [] };

/** One request: the key it was made for. */
type Flight = { readonly key: string };

/** One repository's state in this store. */
type Entry = {
  /** Undefined until the chips first tell the key. */
  key: string | null | undefined;
  /** What the chips show, with the key it was held for. */
  held: HeldPulls;
  /** The latest request made, while it is in flight; undefined when none is. */
  flight: Flight | undefined;
  /** Asked for again while `flight` ran for the same key: once more when it ends. */
  again: boolean;
  /** The remote and address of the last key that had them: the dialog's kept lists are theirs. */
  place: string | undefined;
};

/** Each repository the chips have told a key, until its tab closes (`dropPulls`). */
const entries = new Map<RepoId, Entry>();
/** The renders following each repository's held pull requests (`useHeldPulls`). */
const listeners = new Map<RepoId, Set<() => void>>();

/** How the account stands, as the core last said; null before an answer, or since it changed. */
let standing: PrAccount | null = null;
/** Counts what was learned or cleared: an answer asked for before then is not taken for `standing`, unless it finds an able account lost. */
let standingAge = 0;
/** Counts the account's changes (`refreshAllPulls`): an answer asked for before one is never taken. */
let changeAge = 0;

/** How the account stands for pull requests, as last heard; null when not known. No call. */
export function accountStanding(): PrAccount | null {
  return standing;
}

/** The account stands as `next` (null: not known); answers asked for before this are not taken. */
function learnStanding(next: PrAccount | null): void {
  standing = next;
  standingAge++;
}

/**
 * How the account stands, as an answer, a create or the entry just said: the one place
 * that sees an able account lost. Then every repository is asked again (their chips go)
 * and the dialog's kept lists are dropped, as when the account changes.
 */
export function accountSaid(next: PrAccount): void {
  // No account signed in: the profile button no longer shows one.
  if (next === "SignIn") accountSignedOut();
  // An able account, which the core has just used, while the profile button knows none: it
  // is read once (a call to the core, not to GitHub), so the button shows the login.
  if (next === "Ready") readAccountIfUnknown();
  if (standing === "Ready" && next !== "Ready") refreshAllPulls(next);
  else learnStanding(next);
}

/** A key's parts: the remote the branch pushes to, its address, the current branch, its upstream. */
type KeyParts = [remote: string, address: string, branch: string, upstream: string];

/** The key of `refs` (`KeyParts`, as JSON); null with no branch or no remote it pushes to. */
export function pullsKey(refs: Refs_Serialize): string | null {
  const head = refs.head;
  if (!("Branch" in head) || head.Branch === undefined) return null;
  const branch = head.Branch;
  const remote = pullsRemote(refs);
  if (remote === null) return null;
  const address = refs.remote_addresses?.find((a) => a.name === remote)?.address ?? "";
  const upstream = refs.locals.find((b) => b.name === branch)?.upstream ?? "";
  const parts: KeyParts = [remote, address, branch, upstream];
  return JSON.stringify(parts);
}

/** Whether an answer for `branch` on `remote` is for `key`. */
function answersKey(key: string, branch: string | null, remote: string | null): boolean {
  const [r, , b] = JSON.parse(key) as KeyParts;
  return b === branch && r === remote;
}

/** Tells the listeners of `repoId` that what is held changed. */
function tell(repoId: RepoId) {
  for (const l of [...(listeners.get(repoId) ?? [])]) l();
}

/**
 * Holds `pulls` (sorted, lowest number first) for the entry's current key and tells the
 * listeners; only an empty answer over an empty hold for the same key tells nothing.
 */
function hold(repoId: RepoId, e: Entry, pulls: readonly OpenPull[]) {
  if (pulls.length === 0 && e.held.pulls.length === 0 && e.held.key === (e.key ?? null)) return;
  e.held = { key: e.key ?? null, pulls: [...pulls].sort((a, b) => a.number - b.number) };
  tell(repoId);
}

/**
 * Makes one request for `key`: holds its pull requests only while the key is still this one,
 * tells how the account stands as the header says, and asks once more at its end when
 * asked again meanwhile.
 */
function ask(repoId: RepoId, e: Entry, key: string) {
  const flight: Flight = { key };
  const age = standingAge;
  const change = changeAge;
  e.flight = flight;
  e.again = false;
  // A microtask later: never inside a render or an event's handler, and a command missing
  // or throwing is a failed refresh like any other.
  Promise.resolve()
    .then(() => commands.prRefresh(repoId))
    .then(
      (answer) => {
        const ours = answersKey(key, answer.branch, answer.remote);
        if (ours && entries.get(repoId) === e && e.key === key) hold(repoId, e, answer.open);
        // Of several asked together, the first answer says how the account stands; a later
        // one is taken only when it finds an able account lost, so a loss is never missed.
        const next = answer.account;
        const lost = standing === "Ready" && next !== "Ready";
        if (next !== null && change === changeAge && (age === standingAge || lost)) {
          // A loss heard first while the account stood unknown: the others asked with it may
          // still bring chips read before it, so each is asked once more when it ends.
          if (standing === null && next !== "Ready") {
            for (const [id, other] of entries) if (other !== e && other.flight !== undefined) refreshPulls(id);
          }
          accountSaid(next);
        }
      },
      // Not reported: see the header.
      () => {},
    )
    .then(() => {
      // A request made since (for a new key) is not this one's to end.
      if (e.flight !== flight) return;
      e.flight = undefined;
      // Asked for again while this one ran: once more, if the key is still this one.
      if (e.again && entries.get(repoId) === e && e.key === key) ask(repoId, e, key);
    });
}

/**
 * Asks for `repoId`'s open pull requests, unless there is no key. While a request for the
 * same key is in flight, once more when it ends instead.
 */
export function refreshPulls(repoId: RepoId): void {
  const e = entries.get(repoId);
  if (!e || typeof e.key !== "string") return;
  if (e.flight?.key === e.key) {
    e.again = true;
    return;
  }
  ask(repoId, e, e.key);
}

/**
 * The account changed (signed in, or seen signed out): how it stands is `next` (null: not
 * known until an answer says), every repository with a key is asked again, and the
 * dialog's kept lists are dropped.
 */
export function refreshAllPulls(next: PrAccount | null = null): void {
  learnStanding(next);
  changeAge++;
  forgetLists();
  for (const repoId of [...entries.keys()]) refreshPulls(repoId);
  for (const l of [...accountListeners]) l();
}

/** Told on each account change (`subscribeAccountChanged`). */
const accountListeners = new Set<() => void>();

/** Told each repository forgotten (`subscribeDropped`). */
const droppedListeners = new Set<(repoId: RepoId) => void>();

/** Tells `listener` each repository forgotten (its tab closed: `dropPulls`). */
export function subscribeDropped(listener: (repoId: RepoId) => void): () => void {
  droppedListeners.add(listener);
  return () => void droppedListeners.delete(listener);
}

/** Tells `listener` each time the account changes (`refreshAllPulls`: a sign-in or a sign-out seen). */
export function subscribeAccountChanged(listener: () => void): () => void {
  accountListeners.add(listener);
  return () => void accountListeners.delete(listener);
}

/**
 * The chips tell the key their references give. A new key (the first included) clears
 * what is held and asks; the same key does nothing.
 */
export function followPulls(repoId: RepoId, key: string | null): void {
  listen();
  let e = entries.get(repoId);
  if (!e) entries.set(repoId, (e = { key: undefined, held: NONE, flight: undefined, again: false, place: undefined }));
  if (e.key === key) return;
  e.key = key;
  if (key !== null) {
    // Another remote, or its address moved (another GitHub repository): the dialog's lists
    // kept for the repository were that one's.
    const [remote, address] = JSON.parse(key) as KeyParts;
    const place = JSON.stringify([remote, address]);
    if (e.place !== undefined && e.place !== place) forgetLists(repoId);
    e.place = place;
  }
  hold(repoId, e, []);
  refreshPulls(repoId);
}

/** Holds `pulls` for the repository's current key: the dialog, after a create. */
export function setPulls(repoId: RepoId, pulls: readonly OpenPull[]): void {
  const e = entries.get(repoId);
  if (e && typeof e.key === "string") hold(repoId, e, pulls);
}

/** Forgets the repository (its tab closed): an answer still on its way is dropped. */
export function dropPulls(repoId: RepoId): void {
  forgetLists(repoId);
  for (const l of [...droppedListeners]) l(repoId);
  if (!entries.delete(repoId)) return;
  tell(repoId);
}

/** What is held for `repoId` now. */
export function heldPulls(repoId: RepoId): HeldPulls {
  return entries.get(repoId)?.held ?? NONE;
}

/** Follows `repoId`'s held pull requests; the set is removed with its last listener. */
function subscribe(repoId: RepoId, cb: () => void): () => void {
  let set = listeners.get(repoId);
  if (!set) listeners.set(repoId, (set = new Set()));
  set.add(cb);
  return () => {
    set.delete(cb);
    if (set.size === 0 && listeners.get(repoId) === set) listeners.delete(repoId);
  };
}

/** What is held for `repoId`, with its key, rendering on each change. */
export function useHeldPulls(repoId: RepoId): HeldPulls {
  const sub = useCallback((cb: () => void) => subscribe(repoId, cb), [repoId]);
  return useSyncExternalStore(sub, () => heldPulls(repoId));
}

// ---- The ends of fetches, pulls and pushes ----

/** The fetches, pulls and pushes running, by operation id. */
const running = new Map<string, RepoId>();
/** The unsubscribers of the operations and fetch status; null until the first key. */
let stops: (() => void)[] | null = null;

/** Notes the fetches, pulls and pushes that run, and asks again for each repository one of them ended in. */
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
    refreshPulls(repoId);
  }
}

/** Starts listening to the operations and fetch status, once, at the first key. */
function listen() {
  if (stops) return;
  opsChanged();
  stops = [
    subscribeOps(opsChanged),
    subscribeFetched((repoId, byHand) => {
      // A run of the person's tells its own end, even when this status comes after it.
      if (!byHand && ![...running.values()].includes(repoId)) refreshPulls(repoId);
    }),
  ];
}

/** Tests only: forgets everything and stops listening. */
export function resetPullsForTests(): void {
  stops?.forEach((s) => s());
  stops = null;
  running.clear();
  entries.clear();
  listeners.clear();
  learnStanding(null);
  forgetLists();
}

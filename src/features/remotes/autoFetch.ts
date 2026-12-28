/**
 * Auto fetch as the interface sees it. The timer runs in the core; the interface never
 * runs it, never passes the interval, and never takes part in a background fetch's write
 * (the write gate does not see it: no button is disabled, no write refused, no progress
 * toast). Here:
 *
 * - each repository's fetch status: whether its background fetches are failing (the
 *   status bar's `Auto fetch failing`) and when it was last fetched (the Fetch button's
 *   `Last fetched HH:MM`), read from the core once per repository and kept current by
 *   `FetchStatusChanged`;
 * - the one notification of a failure streak (`AutoFetchFailed`): `Auto fetch failed for
 *   REPOSITORY`, with Git's output and its operation log line. Each later failure of the
 *   streak replaces that line, and the status names the new one, so the notification's
 *   link follows it. It stays out of the status bar, so the receipt of the person's last
 *   action stays there. When the streak's error is `SignInFailed` (the GitHub sign-in
 *   could not answer), that one notification offers `Connect…`. When it carries an access
 *   finding (a GitHub remote GitPerseus's sign-in cannot reach), it is worded as the failed
 *   run's notice is (`github/access.ts`), with the finding's button; the core sends each
 *   finding once per remote, not every minute;
 * - whether the window is visible: once at the start (the timer fetches nothing before),
 *   then on each `visibilitychange`; the timer pauses while it is hidden.
 *
 * Started once, from `main.tsx`; until then nothing is asked and every status is the
 * default.
 */
import { useEffect, useSyncExternalStore } from "react";
import { commands, events, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { accessNotices } from "../github/access";
import { connectAction } from "../github/connect";
import { addNotification, setLogEntry } from "../notify/store";
import { notifyError } from "../oplog/Notice";
import { clockTime } from "../oplog/text";

/** One repository's fetch status, as the status bar and the Fetch button read it. */
export type FetchState = {
  /** Its background fetches are failing: the status bar's `Auto fetch failing`. */
  failing: boolean;
  /** Milliseconds since the Unix epoch, or null before the first fetch of the run. */
  lastFetchedMs: number | null;
};

/** The status of a repository not read yet: not failing, no fetch known. */
const NONE: FetchState = { failing: false, lastFetchedMs: null };

/** Every repository's status, replaced whole on each change so a render sees a new value. */
let statuses: ReadonlyMap<RepoId, FetchState> = new Map();
/** The repositories whose status was asked for or told. */
const known = new Set<RepoId>();
/** Each repository's notification of its current failure streak. */
const streakNotice = new Map<RepoId, number>();
/** The renders following the statuses (`useFetchState`). */
const listeners = new Set<() => void>();
/** The event listeners of the run's start, stopped only by tests. */
let unlistens: Promise<() => void>[] = [];
/** Told the repository of each `FetchStatusChanged`: a fetch of it ended (or a push ended a failure streak). */
const fetchedListeners = new Set<(id: RepoId, byHand: boolean) => void>();
/** `startAutoFetch` ran: only then is a status asked of the core. */
let started = false;
/** Hears a status read that failed: `startAutoFetch`'s `onError`. */
let report: (e: unknown) => void = () => {};
/** Tells the core whether the window is visible; set by `startAutoFetch`, run from the first frame on. */
let onVisibility: (() => void) | null = null;
/** The first frame has been shown: only then does the core hear the window's visibility. */
let framed = false;

/**
 * Holds `status` for repository `id`, moves the failure streak's notification to the
 * newest operation log line, and tells the listeners.
 */
function set(id: RepoId, status: { failing: boolean; last_fetched_ms?: number | null; log_entry?: number | null }) {
  known.add(id);
  const notice = streakNotice.get(id);
  if (status.failing && typeof status.log_entry === "number" && notice !== undefined) {
    setLogEntry(notice, status.log_entry);
  }
  statuses = new Map(statuses).set(id, { failing: status.failing, lastFetchedMs: status.last_fetched_ms ?? null });
  for (const l of [...listeners]) l();
}

/** Follows the statuses; returns the unsubscriber. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/**
 * Listens for the core's fetch status and failures, and tells it when the window is
 * shown or hidden, from the first frame on ([`autoFetchAfterFirstFrame`]). Once per run;
 * `onError` hears a command that failed.
 */
export function startAutoFetch(onError: (e: unknown) => void): void {
  if (started) return;
  started = true;
  report = onError;
  const statusListen = events.fetchStatusChanged.listen(({ payload }) => {
    set(payload.id, payload.status);
    for (const l of [...fetchedListeners]) l(payload.id, payload.by_hand ?? false);
  });
  statusListen.catch(onError);
  const failedListen = events.autoFetchFailed.listen(({ payload }) => notifyAutoFetchFailed(payload.id, payload.error));
  failedListen.catch(onError);
  unlistens = [statusListen, failedListen];
  onVisibility = () => {
    if (!framed) return;
    commands.windowVisible(document.visibilityState !== "hidden").then(
      () => {},
      (e) => onError(toCoreError(e)),
    );
  };
  document.addEventListener("visibilitychange", onVisibility);
}

/**
 * The first frame has been shown: the core hears the window's visibility from now on,
 * and its timer may start. Before, no fetch competes with the launch. Once.
 */
export function autoFetchAfterFirstFrame(): void {
  if (framed) return;
  framed = true;
  onVisibility?.();
}

/** The one notification of a failure streak: kept out of the status bar's receipt. */
export function notifyAutoFetchFailed(id: RepoId, error: unknown): void {
  const err = toCoreError(error);
  // A streak because the sign-in could not answer: the same one notice offers Connect….
  const connect = err.kind === "SignInFailed" ? connectAction() : null;
  // GitHub remotes the sign-in cannot reach: the core sends each finding once, one notice
  // per remote; the streak's notice is the last.
  const logEntry = typeof err.log_entry === "number" ? err.log_entry : null;
  const access = accessNotices(err, (e) => notifyError(e));
  const shown =
    access.length > 0
      ? access.map((a) => ({ message: a.message, detail: a.detail, action: a.action, also: a.also ?? connect }))
      : [{ message: err.message, detail: err.detail ?? null, action: connect, also: null }];
  for (const s of shown) {
    const notice = addNotification({ kind: "error", ...s, logEntry, inStatusBar: false });
    streakNotice.set(id, notice);
  }
}

/**
 * Calls `listener` with the repository of each `FetchStatusChanged` the core sends: a
 * fetch of it ended, the automatic one included. `byHand`: the status follows a fetch or
 * push the person ran, whose own end is told by its operation. Returns the function that
 * stops it.
 */
export function subscribeFetched(listener: (id: RepoId, byHand: boolean) => void): () => void {
  fetchedListeners.add(listener);
  return () => fetchedListeners.delete(listener);
}

/** Repository `id`'s fetch status; asked of the core the first time it is shown. */
export function useFetchState(id: RepoId | null): FetchState {
  const all = useSyncExternalStore(subscribe, () => statuses);
  useEffect(() => {
    if (!started || id === null || known.has(id)) return;
    known.add(id);
    commands.fetchStatus(id).then(
      (status) => set(id, status),
      (e) => report(toCoreError(e)),
    );
  }, [id]);
  return (id !== null && all.get(id)) || NONE;
}

/** Tab `id` closed: its status is dropped. */
export function forgetFetchState(id: RepoId): void {
  known.delete(id);
  streakNotice.delete(id);
  if (!statuses.has(id)) return;
  const next = new Map(statuses);
  next.delete(id);
  statuses = next;
  for (const l of [...listeners]) l();
}

/** `title` with `Last fetched HH:MM` on a line of its own, when a fetch is known. */
export function withLastFetched(title: string, lastFetchedMs: number | null): string {
  if (lastFetchedMs === null) return title;
  return `${title}\nLast fetched ${clockTime(lastFetchedMs)}`;
}

/** Tests only: forgets every status and whether it started. */
export function resetAutoFetchForTests(): void {
  // A later start listens again: the listeners of this one stop, or each event is heard twice.
  for (const u of unlistens) u.then((stop) => stop(), () => {});
  unlistens = [];
  statuses = new Map();
  known.clear();
  streakNotice.clear();
  started = false;
  report = () => {};
  if (onVisibility) document.removeEventListener("visibilitychange", onVisibility);
  onVisibility = null;
  framed = false;
}

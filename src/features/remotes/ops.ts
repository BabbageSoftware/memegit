/**
 * Clone, fetch, pull and push: the operations that talk to a server.
 *
 * Each run is named by an `op_id` made here (a UUID) and passed to its command; the
 * core's `OpProgress` events carry it, and `op_cancel(op_id)` stops the run, which then
 * ends as `Cancelled`. The running operations live in a store outside React, so the
 * status bar's running indicator (`status/RunningIndicator.tsx`) shows them whichever tab
 * is open, a clone included, which has no tab yet. A clone whose address held a password
 * that the core did not use says so once, in an information notice.
 *
 * Fetch, pull and push of a repository each go through its write gate (`writeGate.ts`):
 * pull and push write the repository, and a fetch holds the core's write queue of the
 * repository for its whole run (it changes the remote-tracking branches), so any other
 * write would only wait behind it. The gate makes that wait visible instead: while one
 * runs, the toolbar and every other write action of that repository are disabled, and
 * two remote operations never run on one repository at once. Cancel is not a write: it
 * stays available while the gate is held.
 *
 * A cancellation is a result, not a failure: no error notice, a short "cancelled" line
 * in the running indicator that clears by itself. A run whose repository goes away
 * (`RepoGone`) or whose tab is closed is cancelled. Nothing typed into a credential
 * prompt passes through here.
 */
import { useSyncExternalStore } from "react";
import { commands, events, type CoreError, type ForcedPush, type PullMode, type PushTo, type RepoId, type RepoInfo } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoGone, type Unlisten } from "../../ipc/events";
import { gatedWrite } from "../layout/gatedWrite";
import { cancelWrite, runningWrite } from "../layout/writeGate";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { shownName } from "./shownName";

/** The remote operations the running indicator shows. */
export type OpKind = "Fetch" | "Pull" | "Push" | "Clone";

/** A running (or just ended) operation, as the running indicator shows it. */
export type RemoteOp = {
  /** The run's id, made here; the core's progress events carry it, and Cancel sends it. */
  opId: string;
  /** Which operation it is. */
  kind: OpKind;
  /** The repository it runs in; null for a clone. */
  repoId: RepoId | null;
  /** What is running, e.g. "Fetching memegit". Never holds an address. */
  label: string;
  /** Git's phase name ("Receiving objects"), from the core's fixed list; null before the first. */
  phase: string | null;
  /** The phase's percentage, when Git gives one; null otherwise. */
  percent: number | null;
  /** Cancel was asked for and the run has not ended yet. */
  cancelling: boolean;
  /** A clone whose pasted address held a password, which the core did not use (said once, in a notice). */
  passwordIgnored: boolean;
  /** Set once the run ended as cancelled: shown briefly, then removed. */
  ended: "Cancelled" | null;
};

/** How long a "cancelled" line stays in the running indicator. */
export const ENDED_SHOWN_MS = 5000;

/** The running operations, replaced whole on each change so a render sees a new value. */
let ops: RemoteOp[] = [];
/** Told each change of `ops`. */
const listeners = new Set<() => void>();

/** Holds `next` and tells the listeners. */
function publish(next: RemoteOp[]) {
  ops = next;
  for (const l of [...listeners]) l();
}

/** Changes one operation's fields; a change that alters nothing publishes nothing. */
function update(opId: string, change: Partial<RemoteOp>) {
  const op = ops.find((o) => o.opId === opId);
  // Progress that repeats what is held (the same phase and percent) publishes nothing.
  if (!op || (Object.keys(change) as (keyof RemoteOp)[]).every((k) => op[k] === change[k])) return;
  publish(ops.map((o) => (o.opId === opId ? { ...o, ...change } : o)));
}

/** What a clone whose address held a password tells the person, once, as information. */
export const PASSWORD_IGNORED = "The address held a password. It was not used and is not saved: Git asks for it instead.";

/** The core did not use the password in clone `opId`'s address: said once, for a run of ours only. */
function passwordIgnored(opId: string) {
  const op = ops.find((o) => o.opId === opId);
  if (!op || op.passwordIgnored) return;
  update(opId, { passwordIgnored: true });
  notifyInfo(PASSWORD_IGNORED);
}

/** Drops operation `opId`, if it is held. */
function remove(opId: string) {
  if (ops.some((o) => o.opId === opId)) publish(ops.filter((o) => o.opId !== opId));
}

/** Follows the running operations; returns the unsubscriber. */
export function subscribeOps(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** The running (and just cancelled) operations now. */
export function remoteOps(): RemoteOp[] {
  return ops;
}

/** Every running operation, re-rendering when one changes. */
export function useRemoteOps(): RemoteOp[] {
  return useSyncExternalStore(subscribeOps, remoteOps);
}

// The core's events about operations, listened to only while one runs. A run starts
// only once its listeners are in place, so no event of it is missed (the clone's
// `ClonePasswordIgnored` comes before Git starts).
let eventStops: Unlisten[] | null = null;
/** Settles once the listeners of `listenWhileRunning` are in place. */
let ready: Promise<void> = Promise.resolve();

/** Starts listening to the progress and clone-password events, once while any run; resolves when listening. */
function listenWhileRunning(): Promise<void> {
  if (eventStops) return ready;
  const started = [
    events.opProgress.listen(({ payload }) => update(payload.op_id, { phase: payload.phase, percent: payload.percent ?? null })),
    events.clonePasswordIgnored.listen(({ payload }) => passwordIgnored(payload.op_id)),
  ];
  let stopped = false;
  const fns: (() => void)[] = [];
  eventStops = [
    () => {
      stopped = true;
      fns.forEach((f) => f());
    },
  ];
  ready = Promise.all(
    started.map((p) =>
      p.then(
        (fn) => (stopped ? fn() : fns.push(fn)),
        (e) => console.error("could not listen to operation events", e),
      ),
    ),
  ).then(() => undefined);
  return ready;
}

/** Stops listening once no operation is running (a cancelled one still shown does not count). */
function stopListeningIfIdle() {
  if (ops.some((o) => o.ended === null) || !eventStops) return;
  eventStops.forEach((s) => s());
  eventStops = null;
}

/** A fresh `op_id`. */
export function newOpId(): string {
  return crypto.randomUUID();
}

/** Asks the core to stop `opId`; it then ends as `Cancelled`. Not a write. */
export function cancelOp(opId: string): void {
  const op = ops.find((o) => o.opId === opId);
  if (!op || op.ended !== null || op.cancelling) return;
  update(opId, { cancelling: true });
  commands.opCancel(opId).then(undefined, (e) => notifyError(toCoreError(e)));
}

/** Cancels every run in repository `repoId` (its tab is closing, or it is gone). */
export function cancelRepoOps(repoId: RepoId): void {
  for (const o of ops) if (o.repoId === repoId) cancelOp(o.opId);
}

/**
 * Cancel of the write running in `repoId`: as its remote operation (`cancelOp`) when it is a
 * fetch, pull or push, else through the write gate (`cancelWrite`, whose failure to ask goes
 * to `onError`). With `opId` (the run a Cancel button was drawn for), only that run is asked
 * to stop, or a later write of the same hold: one that started after it ended is left running.
 */
export function cancelRunning(repoId: RepoId, onError: (e: unknown) => void, opId?: string): void {
  const write = runningWrite(repoId);
  if (write === null) return;
  const op = ops.find((o) => o.opId === write.opId && o.ended === null);
  if (op === undefined) cancelWrite(repoId, onError, opId ?? write.opId);
  else if (opId === undefined || opId === op.opId) cancelOp(op.opId);
}

/**
 * Runs `call(opId)` as operation `kind`, shown as `label`, from start to end: registered
 * for progress and cancel, cancelled if `repoId` goes away, and cleared when it ends
 * (briefly kept, marked, when cancelled).
 */
async function track<T>(
  kind: OpKind,
  repoId: RepoId | null,
  label: string,
  call: (opId: string) => Promise<T>,
  opId: string = newOpId(),
): Promise<T> {
  publish([...ops, { opId, kind, repoId, label, phase: null, percent: null, cancelling: false, passwordIgnored: false, ended: null }]);
  const stopGone = repoId === null ? null : onRepoGone(repoId, () => cancelOp(opId));
  try {
    await listenWhileRunning();
    return await call(opId);
  } catch (e) {
    if (toCoreError(e).kind === "Cancelled") {
      update(opId, { ended: "Cancelled", cancelling: false, phase: null, percent: null });
      setTimeout(() => {
        remove(opId);
        stopListeningIfIdle();
      }, ENDED_SHOWN_MS);
      throw e;
    }
    remove(opId);
    throw e;
  } finally {
    stopGone?.();
    if (!ops.some((o) => o.opId === opId && o.ended !== null)) remove(opId);
    stopListeningIfIdle();
  }
}

/** How a repository operation ended, for its caller. */
export type RemoteResult<T> = { ok: true; value: T } | { ok: false; error: CoreError } | null;

/**
 * Runs `kind` in `repoId` as the repository's one write. A failure is shown as a notice
 * unless it is a cancellation or `handled` takes it; the status is read again in every
 * case (a pull may stop with conflicts: the conflict banner follows the status). `null`
 * when another write of the repository is running (said in a notice).
 */
function repoOp<T>(
  kind: Exclude<OpKind, "Clone">,
  repoId: RepoId,
  label: string,
  call: (opId: string) => Promise<T>,
  handled?: (e: CoreError) => boolean,
): Promise<RemoteResult<T>> {
  // The write's own operation id: the indicator's Cancel and the palette's stop the same run.
  return gatedWrite(repoId, label, (opId) => track(kind, repoId, label, call, opId), { handled });
}

/**
 * Fetches every remote of `repoId`, one run each (the toolbar's Fetch and the Pull menu's
 * `Fetch all`). When some fail, the core's notice names them; it is shown on one line, so
 * a name can add no line to it.
 */
export const fetchRepo = (repoId: RepoId, name: string) =>
  repoOp("Fetch", repoId, `Fetching ${name}`, (opId) => commands.fetchAll(repoId, opId), (e) => {
    notifyError({ ...e, message: oneLine(e.message) });
    return true;
  });

/** Fetches remote `remote` of `repoId` only (`Fetch NAME` on its menu). */
export const fetchRemoteRepo = (repoId: RepoId, remote: string) =>
  repoOp("Fetch", repoId, shownName(remote) ? `Fetching ${remote}` : "Fetching a remote", (opId) => commands.fetchRemote(repoId, remote, opId));

/** The notice when the fetch after an add matched `n` (at least one) branches with `remote` by name. */
export const matchedBranches = (n: number, remote: string) =>
  `Matched ${n} ${n === 1 ? "branch" : "branches"} with ${oneLine(remote)} by name.`;

/**
 * Fetches remote `remote` of `repoId` straight after it was added (`Add a remote`, either
 * tab, or `Fork and add remote…`), once the add's write has ended: as `Fetch NAME` does, its
 * own operation with its progress and Cancel in the running indicator; a failure says what a failed `Fetch NAME`
 * says, and the remote stays added. When the fetch ended well and it is still the only
 * remote, the core matches its branches by name (it decides; only the name is sent), and
 * one notice says how many when any were. A match that failed after the fetch ended well
 * is not a failed fetch: its own error notice, as the core worded it
 * (`Fetched NAME, but could not match its branches by name.`).
 */
export const fetchAddedRemote = (repoId: RepoId, remote: string) =>
  repoOp("Fetch", repoId, shownName(remote) ? `Fetching ${remote}` : "Fetching a remote", (opId) =>
    commands.fetchAddedRemote(repoId, remote, opId),
  ).then((r) => {
    if (r?.ok && r.value.unmatched) notifyError(r.value.unmatched);
    else if (r?.ok && r.value.matched > 0) notifyInfo(matchedBranches(r.value.matched, remote));
    return r;
  });

/** Pulls into the current branch of `repoId` from its upstream: as `mode` says, or (null) as the saved default. */
export const pullRepo = (repoId: RepoId, name: string, mode: PullMode | null = null) =>
  repoOp("Pull", repoId, `Pulling into ${name}`, (opId) => commands.pull(repoId, mode, opId));

/**
 * Pulls local branch `branch` of `repoId`: the current branch as Pull does, any other by a
 * fast-forward only, without a checkout (the core decides which, and refuses in words).
 */
export const pullBranchRepo = (repoId: RepoId, branch: string) =>
  repoOp("Pull", repoId, `Pulling ${branch}`, (opId) => commands.pullBranch(repoId, branch, null, opId));

/**
 * Pushes `branch` of `repoId` (null: its current branch), running under `name`, to `to`
 * (null: its upstream); with `forced`, forced with `--force-with-lease` on its lease, and
 * only to the remote and branch confirmed, from the branch and commit confirmed (the core
 * refuses otherwise). `handled` may take the failure (a rejection, to offer force). A push
 * that went through with what followed it failing answers the core's notice (`Pushed
 * BRANCH to REMOTE, but could not make it the upstream.`), shown on one line.
 */
export const pushRepo = (
  repoId: RepoId,
  name: string,
  branch: string | null,
  to: PushTo | null,
  forced: ForcedPush | null,
  handled?: (e: CoreError) => boolean,
) =>
  repoOp(
    "Push",
    repoId,
    forced ? `Force pushing ${name}` : `Pushing ${name}`,
    (opId) => commands.pushBranch(repoId, branch, to, forced, opId),
    handled,
  ).then((r) => {
    if (r?.ok && r.value) notifyError({ ...r.value, message: oneLine(r.value.message) });
    return r;
  });

/**
 * Deletes branch `name` on remote `remote` of `repoId`, leased on `oid`, running under
 * `label`: a push, so it is an operation like one (progress, Cancel). Cannot be undone.
 */
export const deleteRemoteBranchRepo = (repoId: RepoId, label: string, remote: string, name: string, oid: string) =>
  repoOp("Push", repoId, label, (opId) => commands.deleteRemoteBranch(repoId, remote, name, oid, opId));

/**
 * Pushes tag `name` of `repoId` to the active remote (a default only), never forced: a Push step that cannot
 * be undone and ends undo for the steps before it. A tag the remote refuses is the core's
 * failure, in Git's words.
 */
export const pushTagRepo = (repoId: RepoId, name: string): Promise<RemoteResult<null>> =>
  repoOp("Push", repoId, `Pushing tag ${name}`, (opId) => commands.pushTag(repoId, name, opId));

/**
 * Clones `url` into a new folder inside `dest`. The core opens the result in a tab;
 * resolves with it, or null when the clone failed (shown as a notice) or was cancelled.
 * The notice of a failure (the core refusing the address, or Git failing) offers
 * `retry`, which should let the person edit what they asked for and try again.
 */
export function cloneRepo(url: string, dest: string, retry?: () => void): Promise<RepoInfo | null> {
  // The address (it may hold a password) is held by the clone's call only, which goes when
  // the clone settles: nothing made here that outlives it (the failure's notice and its
  // retry) shares a scope with it.
  return track("Clone", null, `Cloning into ${dest}`, cloneCall(url, dest)).then((info) => info, cloneFailed(retry));
}

/** The clone's call: holds the address while the clone runs. */
function cloneCall(url: string, dest: string): (opId: string) => Promise<RepoInfo> {
  return (opId) => commands.clone(url, dest, opId);
}

/** A failed clone's notice, offering `retry` (which holds no password); null for a cancel. */
function cloneFailed(retry: (() => void) | undefined): (e: unknown) => null {
  return (e) => {
    const err = toCoreError(e);
    if (err.kind !== "Cancelled") {
      notifyError(
        err,
        retry
          ? {
              label: "Edit and try again…",
              repoId: null,
              run: (dismiss) => {
                dismiss();
                retry();
              },
            }
          : null,
      );
    }
    return null;
  };
}

/** Tests only: forgets every operation and listener. */
export function resetOpsForTests(): void {
  eventStops?.forEach((s) => s());
  eventStops = null;
  publish([]);
}

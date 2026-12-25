/**
 * Typed listeners for the events the core sends. Each returns a function that stops
 * listening; it is safe to call before the listener is in place.
 */
import { events, type ChangeScope, type GraphProgress, type RepoId } from "./bindings";

/** Stops a listener; called before the listener is in place, it removes it as soon as it is. */
export type Unlisten = () => void;

/** Calls `cb` with every graph progress report for repository `id`. */
export function onGraphProgress(id: RepoId, cb: (p: GraphProgress) => void): Unlisten {
  return listen(events.graphProgress.listen(({ payload }) => {
    if (payload.id === id) cb(payload);
  }));
}

/**
 * Turns Tauri's promised unlisten function into one that can be called at once. `ready`
 * is called once the listener is in place, or could not be put in place (not when stopped
 * before that), so what waits on it never waits forever.
 */
function listen(started: Promise<() => void>, ready?: () => void): Unlisten {
  let stopped = false;
  let stop: (() => void) | null = null;
  started.then(
    (fn) => {
      if (stopped) fn();
      else {
        stop = fn;
        ready?.();
      }
    },
    (e) => {
      console.error("could not listen to a core event", e);
      if (!stopped) ready?.();
    },
  );
  return () => {
    stopped = true;
    stop?.();
  };
}

/** Calls `cb` with the scopes of every change to repository `id`. */
export function onRepoChanged(id: RepoId, cb: (scopes: ChangeScope[]) => void): Unlisten {
  return listen(events.repoChanged.listen(({ payload }) => {
    if (payload.id === id) cb(payload.scopes);
  }));
}

/** Calls `cb` when create `opId` of repository `id` has ended its push and begins its requests. */
export function onPrCreateSending(id: RepoId, opId: string, cb: () => void): Unlisten {
  return listen(events.prCreateSending.listen(({ payload }) => {
    if (payload.id === id && payload.op_id === opId) cb();
  }));
}

/** Calls `cb` when repository `id`'s folder disappears; `ready` once it listens. */
export function onRepoGone(id: RepoId, cb: () => void, ready?: () => void): Unlisten {
  return listen(events.repoGone.listen(({ payload }) => {
    if (payload.id === id) cb();
  }), ready);
}

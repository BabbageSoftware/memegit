/**
 * Requests to the working changes from outside them (the palette, through the
 * workspace): show a file's diff, focus the commit message, turn Amend on, put an undone
 * commit's message back in the commit box. The panel
 * and the commit box may not be mounted yet when asked (a commit was selected, or the
 * status is still being read), so a request is held until a subscriber of its kind
 * takes it, and is delivered once. At most one request of each kind is held per
 * repository: a newer one replaces it, so two quick asks never queue up. Held requests go when their workspace does
 * (`dropChanges`): a request is never delivered to a later mount of the panel. The asks to
 * show something (a file's diff, the message, Amend) also go when the selection leaves the
 * working changes (`dropShowAsks`), so one never fires much later; an undone commit's
 * message stays until the commit box takes it.
 */
import type { RepoId } from "../../ipc/bindings";

/**
 * One request: show `path`'s diff on `side`, focus the commit summary, turn Amend on, or put
 * an undone commit's `message` in the commit box (taken only when both fields are blank).
 */
export type ChangesRequest =
  | { kind: "showFile"; side: "Unstaged" | "Staged"; path: string }
  | { kind: "focusMessage" }
  | { kind: "amend" }
  | { kind: "undoneMessage"; message: string };

/** A mounted taker of the requests of `kinds`. */
type Subscriber = { kinds: ChangesRequest["kind"][]; handle: (r: ChangesRequest) => void };

/** Per repository, the latest request of each kind no subscriber has taken. */
const held = new Map<RepoId, ChangesRequest[]>();
/** Per repository, the mounted takers; the first of a request's kind takes it. */
const subscribers = new Map<RepoId, Set<Subscriber>>();

/** Hands `request` to a mounted taker of its kind now, or holds it in place of an older one of that kind. */
export function askChanges(repoId: RepoId, request: ChangesRequest): void {
  const taker = [...(subscribers.get(repoId) ?? [])].find((s) => s.kinds.includes(request.kind));
  if (taker) return taker.handle(request);
  held.set(repoId, [...(held.get(repoId) ?? []).filter((r) => r.kind !== request.kind), request]);
}

/** Drops `repoId`'s held requests: its workspace was withdrawn, or the repository is gone. */
export function dropChanges(repoId: RepoId): void {
  held.delete(repoId);
}

/** Drops `repoId`'s held asks to show something: the selection left the working changes before they were taken. */
export function dropShowAsks(repoId: RepoId): void {
  const rest = (held.get(repoId) ?? []).filter((r) => r.kind === "undoneMessage");
  if (rest.length > 0) held.set(repoId, rest);
  else held.delete(repoId);
}

/** Takes `repoId`'s requests of `kinds`, those held first; returns the function that stops. */
export function onChangesRequest(repoId: RepoId, kinds: ChangesRequest["kind"][], handle: (r: ChangesRequest) => void): () => void {
  const sub: Subscriber = { kinds, handle };
  let set = subscribers.get(repoId);
  if (!set) subscribers.set(repoId, (set = new Set()));
  set.add(sub);
  const waiting = held.get(repoId) ?? [];
  const mine = waiting.filter((r) => kinds.includes(r.kind));
  if (mine.length > 0) {
    const rest = waiting.filter((r) => !kinds.includes(r.kind));
    if (rest.length > 0) held.set(repoId, rest);
    else held.delete(repoId);
    for (const r of mine) handle(r);
  }
  return () => {
    set.delete(sub);
    if (set.size === 0 && subscribers.get(repoId) === set) subscribers.delete(repoId);
  };
}

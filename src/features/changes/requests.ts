/**
 * Requests to the working changes from outside them (the palette, through the
 * workspace): show a file's diff, focus the commit message, turn Amend over. The panel
 * and the commit box may not be mounted yet when asked (a commit was selected, or the
 * status is still being read), so a request is held until a subscriber of its kind
 * takes it, and is delivered once.
 */
import type { RepoId } from "../../ipc/bindings";

export type ChangesRequest =
  | { kind: "showFile"; side: "Unstaged" | "Staged"; path: string }
  | { kind: "focusMessage" }
  | { kind: "amend" };

type Subscriber = { kinds: ChangesRequest["kind"][]; handle: (r: ChangesRequest) => void };

const held = new Map<RepoId, ChangesRequest[]>();
const subscribers = new Map<RepoId, Set<Subscriber>>();

export function askChanges(repoId: RepoId, request: ChangesRequest): void {
  const taker = [...(subscribers.get(repoId) ?? [])].find((s) => s.kinds.includes(request.kind));
  if (taker) return taker.handle(request);
  held.set(repoId, [...(held.get(repoId) ?? []), request]);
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

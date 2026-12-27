/**
 * What the interface shows of an access finding: a network run on a GitHub remote failed
 * and the core found memegit's sign-in cannot reach the repository (`CoreError.access`).
 *
 * - The failed run's notice (`accessNotice`): the finding's headline in place of Git's
 *   line, then its reason and Git's own words as the detail, and the finding's button
 *   (`accessAction`), which asks the core to open the page for that finding on that
 *   remote: the interface never sends an address, the core builds it from its own mark.
 * - The marks: per tab, one per remote with a finding, as the core sends them
 *   (`GithubAccessChanged`, listened to from the start, `startAccessMarks`). In memory only;
 *   the core clears a mark when a run on its remote succeeds. The side panel's remote line
 *   shows one (`useAccessMarks`) and its menu offers the button (`accessMarkOf`).
 * - `openAppAccess`: the repository picker's `Grant access on GitHub`, the app's access page.
 *
 * Owner, name and login are shown only through `oneLine` (`sentences.ts`).
 */
import { useSyncExternalStore } from "react";
import { commands, events, type AccessNote, type CoreError, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import type { NoticeAction } from "../notify/store";
import { accessButton, accessHeadline, accessReason } from "./sentences";

/** No marks: the same array each time, so a render sees no change. */
const NONE: readonly AccessNote[] = [];

/** The marks by tab, replaced whole on each change. */
let marks: ReadonlyMap<RepoId, readonly AccessNote[]> = new Map();
/** The renders following the marks. */
const listeners = new Set<() => void>();
/** Set once the core's `GithubAccessChanged` is listened to. */
let listening = false;

/** Holds `next` as tab `id`'s marks and tells the listeners. */
function setMarks(id: RepoId, next: readonly AccessNote[]) {
  const all = new Map(marks);
  if (next.length === 0) all.delete(id);
  else all.set(id, next);
  marks = all;
  for (const l of [...listeners]) l();
}

/** Follows the marks; returns the unsubscriber. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Listens to the core's changes of the marks, once per run; `onError` hears a failure to listen. */
export function startAccessMarks(onError: (e: unknown) => void): void {
  if (listening) return;
  listening = true;
  events.githubAccessChanged.listen(({ payload }) => setMarks(payload.id, payload.marks)).catch(onError);
}

/** Tab `id`'s marks, re-rendering when they change. */
export function useAccessMarks(id: RepoId): readonly AccessNote[] {
  return useSyncExternalStore(subscribe, () => marks.get(id) ?? NONE);
}

/** Remote `remote`'s mark in tab `id`, when one is held. */
export function accessMarkOf(id: RepoId, remote: string): AccessNote | null {
  return marks.get(id)?.find((m) => m.remote === remote) ?? null;
}

/** Asks the core to open the page of `note`'s finding; a refusal is told to `onError`. */
export function openAccessPage(note: AccessNote, onError: (e: CoreError) => void): void {
  commands.githubAccessOpen(note.tab, note.remote).then(
    () => {},
    (e) => onError(toCoreError(e)),
  );
}

/** Asks the core to open memegit's access page on GitHub; a refusal is told to `onError`. */
export function openAppAccess(onError: (e: CoreError) => void): void {
  commands.githubAppAccessOpen().then(
    () => {},
    (e) => onError(toCoreError(e)),
  );
}

/** The finding's button on a notice: opens its page; the notice stays (the access is not granted yet). */
export function accessAction(note: AccessNote, onError: (e: CoreError) => void): NoticeAction {
  return { label: accessButton(note.finding), repoId: note.tab, run: () => openAccessPage(note, onError) };
}

/** What a failure with an access finding shows: the headline, the reason then Git's words, and the button. */
export type AccessNotice = { message: string; detail: string; action: NoticeAction };

/** The notice of `err` when it carries an access finding; null otherwise. */
export function accessNotice(err: CoreError, onError: (e: CoreError) => void): AccessNotice | null {
  const note = err.access;
  if (!note) return null;
  const git = [err.message, err.detail].filter((t): t is string => typeof t === "string" && t !== "").join("\n");
  return { message: accessHeadline(note), detail: `${accessReason(note)}\n\n${git}`, action: accessAction(note, onError) };
}

/** Tests only: forgets every mark. */
export function resetAccessForTests(): void {
  marks = new Map();
  for (const l of [...listeners]) l();
}

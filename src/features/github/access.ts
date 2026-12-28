/**
 * What the interface shows of an access finding: a network run on a GitHub remote failed
 * and the core found GitPerseus's sign-in cannot reach the repository (`CoreError.access`).
 *
 * - The failed run's notices (`accessNotices`), one per remote with a finding: the finding's
 *   headline in place of Git's line, then its reason and Git's own words as the detail,
 *   and the finding's button (`accessAction`), which asks the core to open the page for
 *   that finding on that remote: the interface never sends an address, the core builds it
 *   from its own mark. A read-only finding also offers `Grant access on GitHub` (GitHub may
 *   answer so for an organisation that has not approved GitPerseus). A button whose finding
 *   is gone says so (`accessGone`) and opens nothing.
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
import { addNotification, type NoticeAction } from "../notify/store";
import { GRANT_ACCESS, accessButton, accessGone, accessHeadline, accessReason } from "./sentences";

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

/**
 * Asks the core to open the page of `note`'s finding; a refusal is told to `onError`. When
 * the finding is gone (a run worked, the remote or the account changed), nothing opens and
 * a plain sentence says so.
 */
export function openAccessPage(note: AccessNote, onError: (e: CoreError) => void): void {
  commands.githubAccessOpen(note.tab, note.remote).then(
    (opened) => {
      // Information, not an error: it leaves by itself.
      if (opened === false) addNotification({ kind: "info", message: accessGone(note), detail: null, leaves: true });
    },
    (e) => onError(toCoreError(e)),
  );
}

/** Asks the core to open GitPerseus's access page on GitHub; a refusal is told to `onError`. */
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

/** `Grant access on GitHub` beside a read-only finding's `Open on GitHub`: GitPerseus's access page. */
export function grantAction(note: AccessNote, onError: (e: CoreError) => void): NoticeAction {
  return { label: GRANT_ACCESS, repoId: note.tab, run: () => openAppAccess(onError) };
}

/**
 * What one finding of a failure shows: the headline, the reason then Git's words, the
 * button, and for a read-only finding `Grant access on GitHub` beside it (`also`; null for
 * the others, which leave that place to the caller's offer).
 */
export type AccessNotice = { message: string; detail: string; action: NoticeAction; also: NoticeAction | null };

/** The notices of `err`, one per remote with an access finding, in remote order; empty when it carries none. */
export function accessNotices(err: CoreError, onError: (e: CoreError) => void): AccessNotice[] {
  const git = [err.message, err.detail].filter((t): t is string => typeof t === "string" && t !== "").join("\n");
  return (err.access ?? []).map((note) => ({
    message: accessHeadline(note),
    detail: `${accessReason(note)}\n\n${git}`,
    action: accessAction(note, onError),
    also: note.finding === "ReadOnly" ? grantAction(note, onError) : null,
  }));
}

/** Tests only: forgets every mark. */
export function resetAccessForTests(): void {
  marks = new Map();
  for (const l of [...listeners]) l();
}

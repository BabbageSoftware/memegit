/**
 * The GitHub account as the interface last learned it from the core's `githubStatus`:
 * whether sign-in is set up in this build, whether an account is connected, and its login
 * (only when it has a GitHub login's shape). The profile button shows it.
 *
 * It is told by whoever already learns how the account stands: the Settings GitHub section
 * (each read and each action's answer, a disconnect included), the profile button when
 * pressed while nothing is known, the GitHub dialogs' reads, and the pull requests store
 * when an answer says no account is signed in (`accountSignedOut`). It reads the core's
 * status itself in one place only, `readAccount` (one read at a time, the newest
 * answer kept; a call to the core, never to GitHub), asked by the Connect dialog when a
 * connect ends approved (wherever it was opened from) and by the pull requests store on
 * its first `Ready` answer while nothing is known. Null until then: at launch nothing
 * reads it (the first read may open the system store), so the profile button says `Sign in`
 * until an answer of the core's has used the token.
 *
 * It also holds the ask that the settings, opened next, open at a section (`askSettingsAt`):
 * the profile button asks for `GitHub`. It lives here, not in the settings, so the toolbar
 * does not load the settings screen (loaded lazily) to ask.
 */
import { useSyncExternalStore } from "react";
import { commands, type GithubStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";

/**
 * What the profile button shows: whether sign-in is set up in this build (`setUp`),
 * whether an account is connected (`connected`), and its login (`login`; null when not
 * connected or not known yet). Never the token.
 */
export type KnownAccount = { readonly setUp: boolean; readonly connected: boolean; readonly login: string | null };

/** The account as last learned; null before anything read it, and after a sign-out seen. */
let known: KnownAccount | null = null;
/** The renders following the account (`useKnownAccount`). */
const listeners = new Set<() => void>();

/** Follows the account; returns the unsubscriber. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** The account as last learned; null before anything read it. */
export function knownAccount(): KnownAccount | null {
  return known;
}

/** The account as last learned, re-rendering when it changes; reads nothing itself. */
export function useKnownAccount(): KnownAccount | null {
  return useSyncExternalStore(subscribe, knownAccount);
}

/** The core said `s`: only what the profile button shows is kept. */
export function tellAccount(s: GithubStatus): void {
  // A read succeeded: a failing streak of `readAccount` is over.
  failing = false;
  const next: KnownAccount = { setUp: s.set_up, connected: s.connected, login: s.connected ? (s.login ?? null) : null };
  if (known && known.setUp === next.setUp && known.connected === next.connected && known.login === next.login) return;
  set(next);
}

/** Holds `next` and tells the listeners. */
function set(next: KnownAccount | null) {
  known = next;
  for (const l of [...listeners]) l();
}

/** The read in flight, if any; `again`: asked for again while it runs. */
let reading: Promise<void> | null = null;
/** A read was asked for while `reading` ran: one more follows it. */
let again = false;
/** Whether every ask made while the read ran was automatic: the read after it is then too. */
let againAutomatic = true;
/**
 * A failed read's notice was raised, and since then no read succeeded and the person did
 * not ask: a read made on no one's ask (`readAccountIfUnknown`) that fails says nothing more.
 */
let failing = false;

/**
 * Reads how the account stands from the core (`githubStatus`) and tells the store. One
 * read at a time: asked again while one runs, it reads once more after it, so the answer
 * kept is never older than the ask (a read begun before a connect cannot win). A failure
 * is a notice, once per streak of failures for reads no one asked for (`automatic`).
 */
export function readAccount(automatic = false): Promise<void> {
  if (reading) {
    again = true;
    againAutomatic &&= automatic;
    return reading;
  }
  reading = Promise.resolve()
    .then(() => commands.githubStatus())
    .then((s) => {
      // A newer read follows: this answer may be from before what it was asked for.
      if (!again) tellAccount(s);
    })
    .catch((e: unknown) => {
      if (again || (automatic && failing)) return;
      failing = true;
      notifyError(toCoreError(e));
    })
    .finally(() => {
      reading = null;
      if (again) {
        const next = againAutomatic;
        again = false;
        againAutomatic = true;
        void readAccount(next);
      }
    });
  return reading;
}

/**
 * `readAccount` when nothing is known and no read runs: for an answer that only says an
 * able account exists (the pull requests store's `Ready`), which asks nothing more once
 * one read is on its way. No one asked for it: while its reads keep failing, the failure
 * is said once.
 */
export function readAccountIfUnknown(): void {
  if (known === null && reading === null) void readAccount(true);
}

/**
 * The person asked about the account (opened Settings → GitHub, or pressed Connect): the
 * next failed read is said again.
 */
export function accountAsked(): void {
  failing = false;
}

/**
 * A connect ended approved: an account is connected. Its login is not known until the
 * next status read (it may be another account than before).
 */
export function accountConnected(): void {
  if (known?.connected && known.login === null) return;
  set({ setUp: true, connected: true, login: null });
}

/**
 * An answer said no account is signed in (GitHub dropped the sign-in). Held as connected,
 * the account is not known any more: the profile button says `Sign in`, and pressed it
 * reads how the account stands before going anywhere.
 */
export function accountSignedOut(): void {
  if (known?.connected) set(null);
}

/** Tests only: nothing known, no section asked for. */
export function resetAccountForTests(): void {
  sectionAsked = null;
  reading = null;
  again = false;
  againAutomatic = true;
  failing = false;
  set(null);
}

/** A section of the settings screen. */
export type SettingsSection = "General" | "Appearance" | "GitHub" | "GitFlow";

/** The section the next settings opened open at; null: their first. */
let sectionAsked: SettingsSection | null = null;

/** Asks that the settings, opened next, open at `section`. */
export function askSettingsAt(section: SettingsSection): void {
  sectionAsked = section;
}

/** The section asked for and not opened at yet; null when none. */
export function settingsSectionAsked(): SettingsSection | null {
  return sectionAsked;
}

/** The settings opened at the section asked for. */
export function settingsSectionOpened(): void {
  sectionAsked = null;
}

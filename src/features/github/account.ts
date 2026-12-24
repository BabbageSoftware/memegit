/**
 * The GitHub account as the interface last learned it from the core's `githubStatus`:
 * whether sign-in is set up in this build, whether an account is connected, and its login
 * (only when it has a GitHub login's shape). The profile button shows it.
 *
 * Nothing here asks the core. It is told by whoever already learns how the account
 * stands: the Settings GitHub section (each read and each action's answer, a disconnect
 * included), the profile button when pressed while nothing is known, the Connect dialog
 * when a connect ends approved (wherever it was opened from; the login is not known then
 * until a read says it), the sign-in layer's read after such a connect, and the pull
 * requests store when an answer says no account is signed in (`accountSignedOut`). Null
 * until one of them has: at launch nothing reads it (the first read may open the
 * Keychain), so the profile button says `Sign in` until then.
 *
 * It also holds the profile button's ask that the settings, opened next, show the GitHub
 * section (`askToShowGithubSection`). It lives here, not in the section, so the toolbar
 * does not load the section (which the settings load lazily) to ask.
 */
import { useSyncExternalStore } from "react";
import type { GithubStatus } from "../../ipc/bindings";

export type KnownAccount = { readonly setUp: boolean; readonly connected: boolean; readonly login: string | null };

let known: KnownAccount | null = null;
const listeners = new Set<() => void>();

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** The account as last learned; null before anything read it. */
export function knownAccount(): KnownAccount | null {
  return known;
}

export function useKnownAccount(): KnownAccount | null {
  return useSyncExternalStore(subscribe, knownAccount);
}

/** The core said `s`: only what the profile button shows is kept. */
export function tellAccount(s: GithubStatus): void {
  const next: KnownAccount = { setUp: s.set_up, connected: s.connected, login: s.connected ? (s.login ?? null) : null };
  if (known && known.setUp === next.setUp && known.connected === next.connected && known.login === next.login) return;
  set(next);
}

function set(next: KnownAccount | null) {
  known = next;
  for (const l of [...listeners]) l();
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

/** Tests only: nothing known. */
export function resetAccountForTests(): void {
  showAsked = false;
  set(null);
}

/** The next settings opened show the GitHub section (the profile button asked). */
let showAsked = false;

/** Asks that the settings, opened next, show the GitHub section. */
export function askToShowGithubSection(): void {
  showAsked = true;
}

/** Whether showing the section is asked for and not done yet. */
export function githubSectionAsked(): boolean {
  return showAsked;
}

/** The section was shown as asked. */
export function githubSectionShown(): void {
  showAsked = false;
}

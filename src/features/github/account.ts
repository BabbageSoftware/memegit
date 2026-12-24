/**
 * The GitHub account as the interface last learned it from the core's `githubStatus`:
 * whether sign-in is set up in this build, whether an account is connected, and its login
 * (only when it has a GitHub login's shape). The profile button shows it.
 *
 * Nothing here asks the core. It is told by whoever already reads the status: the
 * Settings GitHub section (each read and each action's answer), the profile button when
 * pressed while nothing is known, and the sign-in layer after a connect from a notice.
 * Null until one of them has: at launch nothing reads it (the first read may open the
 * Keychain), so the profile button says `Sign in` until then.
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
  known = next;
  for (const l of [...listeners]) l();
}

/** Tests only: nothing known. */
export function resetAccountForTests(): void {
  known = null;
  for (const l of [...listeners]) l();
}

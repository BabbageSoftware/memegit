/**
 * The Connect dialog opened from outside Settings: by the profile button and by the
 * `Connect…` button on a sign-in notice. `openConnect` asks for it; the sign-in layer
 * (`SignInLayer`, mounted once by the app) shows it while asked for.
 *
 * Opened from a notice, the notice's offer ends once the account is connected (its
 * button goes); a cancelled dialog leaves the notice as it was.
 */
import { useSyncExternalStore } from "react";
import { endActions, type NoticeAction } from "../notify/store";

/** The button on a sign-in notice. */
export const CONNECT = "Connect…";

/** The dialog is asked for; `onConnected` runs once an account is connected through it. */
export type ConnectAsk = { readonly onConnected: () => void };

/** The ask in force; null while the dialog is not asked for. */
let asked: ConnectAsk | null = null;
/** The renders following the ask (`useConnectAsk`). */
const listeners = new Set<() => void>();

/** Holds `next` and tells the listeners. */
function set(next: ConnectAsk | null) {
  asked = next;
  for (const l of [...listeners]) l();
}

/** Follows the ask; returns the unsubscriber. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Asks for the Connect dialog. Asked again while it is open, the newer ask is the one kept. */
export function openConnect(onConnected: () => void = () => {}): void {
  set({ onConnected });
}

/** The dialog closed (cancelled, ended, or connected). */
export function closeConnect(): void {
  if (asked !== null) set(null);
}

/** What the dialog was asked with; null while not asked for. */
export function connectAsk(): ConnectAsk | null {
  return asked;
}

/** What the dialog was asked with, re-rendering when it changes; null while not asked for. */
export function useConnectAsk(): ConnectAsk | null {
  return useSyncExternalStore(subscribe, connectAsk);
}

/** Every `Connect…` made: connected through one, every notice's offer ends. */
const offers = new WeakSet<NoticeAction>();

/**
 * `Connect…` for a notice: opens the Connect dialog; connected through it, the offer ends.
 * It belongs to no repository (the sign-in is the app's), so it stays when a tab closes.
 */
export function connectAction(): NoticeAction {
  const offer: NoticeAction = { label: CONNECT, repoId: null, run: (dismiss) => openConnect(() => (dismiss(), endConnectOffers())) };
  offers.add(offer);
  return offer;
}

/** An account is connected (however it was): every notice's `Connect…` offer ends. */
export function endConnectOffers(): void {
  endActions((a) => offers.has(a));
}

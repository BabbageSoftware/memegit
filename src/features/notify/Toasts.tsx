/**
 * The toasts: a column in the bottom-right corner, above the status bar, floating over the
 * window (a portal, so nothing in the app moves). Notification cards are on top, newest
 * first, at most {@link MAX_CARDS}; with more, a line under them says `+N more` and opens
 * the inbox. Under that is the progress toast's place (`corner.ts`), so running operations
 * keep their corner and the cards stack above them. The column never runs past the window:
 * it is bounded by the window's height, and the cards scroll inside it.
 *
 * A card stays until dismissed unless its notification `leaves` (by default information
 * does and an error does not; a caller may choose otherwise, as information with a button
 * does): then, once it is among the cards shown, it leaves by itself after
 * {@link INFO_LEAVES_MS} (a card waiting under `+N more` does not count down); the wait
 * starts again while the pointer is over the card or focus is inside it (also while the
 * window is in the background, focus still in the card), so a card never leaves with focus
 * in it.
 * Dismissing a card, or its leaving, keeps the notification in the inbox.
 *
 * Focus is never dropped: a card with focus in it keeps its place among the three until
 * focus leaves it, and after `Dismiss` pressed with focus in the card focus goes to the
 * card now in its place, else to `+N more`, else back to where it was before it came into
 * the cards (the bell if that is gone).
 *
 * A card is announced (an error as an alert, information as a status) when its notification
 * is raised: a card that shows again from under the others is not announced again.
 *
 * The column sits above every modal layer (`data-mg-above-layers`), so a card can be
 * dismissed by pointer while a dialog is open; a press on it then does not take focus out
 * of the dialog.
 */
import { useEffect, useRef, useState } from "react";
import { createPortal, flushSync } from "react-dom";
import { reachable, topLayer } from "../layout/layers";
import { useKnownAccount } from "../github/account";
import { endConnectOffers } from "../github/connect";
import { Card } from "./Card";
import { setCornerSlot } from "./corner";
import { INBOX_TOGGLE, openInbox } from "./Inbox";
import { dismissCard, useNotifications, type Notification } from "./store";

/** How long a card whose notification `leaves` stays, once it is among the cards shown. */
export const INFO_LEAVES_MS = 6000;

/** How many cards show at once. */
export const MAX_CARDS = 3;

/**
 * Whether a blur is the window losing the focus (another app, another window): focus
 * goes nowhere in the document and comes back where it was, so a card keeps its hold.
 */
const windowBlur = (e: { relatedTarget: EventTarget | null }) => e.relatedTarget === null && !document.hasFocus();

/** The notification whose card holds the focus, from a focus event inside the column. */
function cardOf(target: EventTarget | null): number | null {
  const el = target instanceof Element ? target.closest("[data-notification]") : null;
  return el ? Number(el.getAttribute("data-notification")) : null;
}

/**
 * The corner's column of cards, drawn once by the app; no props. It also ends every
 * `Connect…` offer once an account is known to be connected.
 */
export function Toasts() {
  const shown = useNotifications().filter((n) => n.card);
  // An account connected, from a notice or anywhere else (the profile button, Settings):
  // no notice offers `Connect…` any more. Follows the account as known; reads nothing.
  const connected = useKnownAccount()?.connected === true;
  useEffect(() => {
    if (connected) endConnectOffers();
  }, [connected]);
  // The card with focus in it: it keeps its place among the three.
  const [held, setHeld] = useState<number | null>(null);
  const kept = held === null ? undefined : shown.find((n) => n.id === held);
  const first = shown.slice(0, MAX_CARDS);
  const visible = kept && !first.includes(kept) ? [...shown.slice(0, MAX_CARDS - 1), kept] : first;
  const rest = shown.length - visible.length;

  const dock = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  // The last element outside the column that had focus: where focus goes back to.
  const before = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const track = (e: FocusEvent) => {
      if (e.target instanceof HTMLElement && !dock.current?.contains(e.target)) before.current = e.target;
    };
    document.addEventListener("focusin", track);
    return () => document.removeEventListener("focusin", track);
  }, []);

  const dismiss = (id: number) => {
    const card = list.current?.querySelector(`[data-notification="${id}"]`) ?? null;
    const focused = card !== null && card.contains(document.activeElement);
    const index = card ? [...list.current!.children].indexOf(card) : -1;
    flushSync(() => {
      dismissCard(id);
      setHeld((h) => (h === id ? null : h));
    });
    if (!focused) return;
    const next =
      list.current?.children[index]?.querySelector<HTMLElement>("button") ?? dock.current?.querySelector<HTMLElement>("[data-mg-more]") ?? null;
    if (next) next.focus();
    else if (reachable(before.current)) before.current.focus();
    else document.querySelector<HTMLElement>(`[${INBOX_TOGGLE}]`)?.focus();
  };

  return createPortal(
    <div
      ref={dock}
      onFocus={(e) => setHeld(cardOf(e.target))}
      onBlur={(e) => {
        if (cardOf(e.relatedTarget) === null && !windowBlur(e)) setHeld(null);
      }}
      data-mg-corner=""
      data-mg-above-layers=""
      // While a dialog is open a press here keeps the focus in the dialog.
      onMouseDown={(e) => topLayer() !== null && e.preventDefault()}
      className="pointer-events-none fixed right-3 bottom-9 z-[70] flex max-h-[calc(100vh-3rem)] w-80 flex-col gap-2 text-sm text-fg"
    >
      <ul ref={list} aria-label="Notifications" className="pointer-events-auto flex min-h-0 flex-col gap-2 overflow-y-auto empty:hidden">
        {visible.map((n) => (
          <Toast key={n.id} n={n} onDismiss={() => dismiss(n.id)} />
        ))}
      </ul>
      {rest > 0 && (
        <button
          type="button"
          data-mg-more=""
          className="pointer-events-auto shrink-0 self-end rounded border border-border bg-surface px-2 py-0.5 text-xs text-accent shadow hover:underline"
          onClick={() => openInbox()}
        >
          +{rest} more
        </button>
      )}
      <div ref={setCornerSlot} className="pointer-events-auto shrink-0 empty:hidden" />
    </div>,
    document.body,
  );
}

/** Each notification's count when its card was last announced. */
const announced = new Map<number, number>();

/**
 * One card in the column: `n`'s card, live when this raise was not announced yet, leaving
 * by itself when `n.leaves` and neither the pointer nor focus is on it. `onDismiss` runs
 * on its `Dismiss`.
 */
function Toast({ n, onDismiss }: { n: Notification; onDismiss: () => void }) {
  // Live unless this raise was announced already (decided when the card mounts), and live
  // again when it is raised again while shown.
  const [mounted] = useState(() => ({ live: (announced.get(n.id) ?? 0) < n.count, count: n.count }));
  const live = mounted.live || n.count > mounted.count;
  useEffect(() => {
    if ((announced.get(n.id) ?? 0) < n.count) announced.set(n.id, n.count);
  }, [n.id, n.count]);
  const [pointer, setPointer] = useState(false);
  const [focus, setFocus] = useState(false);
  useEffect(() => {
    if (!n.leaves || pointer || focus) return;
    const t = setTimeout(() => dismissCard(n.id), INFO_LEAVES_MS);
    return () => clearTimeout(t);
    // Raised again (`at`): the wait starts again.
  }, [n.id, n.leaves, n.at, pointer, focus]);
  return (
    <li
      data-notification={n.id}
      onMouseEnter={() => setPointer(true)}
      onMouseLeave={() => setPointer(false)}
      onFocus={() => setFocus(true)}
      onBlur={(e) => {
        if (windowBlur(e)) return;
        if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setFocus(false);
      }}
    >
      <Card n={n} live={live} look="toast" onDismiss={onDismiss} />
    </li>
  );
}

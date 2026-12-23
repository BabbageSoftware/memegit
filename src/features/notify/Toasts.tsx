/**
 * The toasts: a column in the bottom-right corner, above the status bar, floating over the
 * window (a portal, so nothing in the app moves). Notification cards are on top, newest
 * first, at most {@link MAX_CARDS}; with more, a line under them says `+N more` and opens
 * the inbox. Under that is the progress toast's place (`corner.ts`), so running operations
 * keep their corner and the cards stack above them.
 *
 * An error's card stays until dismissed. Information's leaves by itself after
 * {@link INFO_LEAVES_MS}; the wait starts again while the pointer is over the card or
 * focus is inside it, so a card never leaves with focus in it. Dismissing a card, or its
 * leaving, keeps the notification in the inbox.
 *
 * A card is announced (an error as an alert, information as a status) when its notification
 * is raised: a card that shows again from under the others is not announced again.
 *
 * The column sits above every modal layer (`data-mg-above-layers`), so a card can be
 * dismissed by pointer while a dialog is open; a press on it then does not take focus out
 * of the dialog.
 */
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { topLayer } from "../layout/layers";
import { Card } from "./Card";
import { setCornerSlot } from "./corner";
import { openInbox } from "./Inbox";
import { dismissCard, useNotifications, type Notification } from "./store";

/** How long information's card stays by itself. */
export const INFO_LEAVES_MS = 6000;

/** How many cards show at once. */
export const MAX_CARDS = 3;

export function Toasts() {
  const shown = useNotifications().filter((n) => n.card);
  const rest = shown.length - MAX_CARDS;
  return createPortal(
    <div
      data-mg-corner=""
      data-mg-above-layers=""
      // While a dialog is open a press here keeps the focus in the dialog.
      onMouseDown={(e) => topLayer() !== null && e.preventDefault()}
      className="pointer-events-none fixed right-3 bottom-9 z-[70] flex w-80 flex-col gap-2 text-sm text-fg"
    >
      <ul aria-label="Notifications" className="pointer-events-auto flex flex-col gap-2 empty:hidden">
        {shown.slice(0, MAX_CARDS).map((n) => (
          <Toast key={n.id} n={n} />
        ))}
      </ul>
      {rest > 0 && (
        <button
          type="button"
          className="pointer-events-auto self-end rounded border border-border bg-surface px-2 py-0.5 text-xs text-accent shadow hover:underline"
          onClick={() => openInbox()}
        >
          +{rest} more
        </button>
      )}
      <div ref={setCornerSlot} className="pointer-events-auto empty:hidden" />
    </div>,
    document.body,
  );
}

/** Each notification's count when its card was last announced. */
const announced = new Map<number, number>();

function Toast({ n }: { n: Notification }) {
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
      onMouseEnter={() => setPointer(true)}
      onMouseLeave={() => setPointer(false)}
      onFocus={() => setFocus(true)}
      onBlur={(e) => {
        if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setFocus(false);
      }}
    >
      <Card n={n} live={live} look="toast" onDismiss={() => dismissCard(n.id)} />
    </li>
  );
}

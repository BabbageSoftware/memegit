/**
 * A failure's card opened upward from the status bar: the same card as its toast, shown
 * also when the toast was dismissed, not live (it was announced once, on its toast).
 *
 * Opened, it takes the focus. It closes with Escape while focus is in it or on nothing
 * (focus goes back to the status bar's button), with a press outside it, with the button again, when its notification goes, and
 * when a dialog opens. `Dismiss` here dismisses the card and marks the failure read, so the
 * status bar shows the last step's receipt again.
 *
 * A portal, fixed above the status bar's right end: opening it moves nothing.
 */
import { useEffect, useLayoutEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { reachable, subscribeLayers, topLayer } from "../layout/layers";
import { Card } from "./Card";
import { dismissCard, markRead, useNotifications } from "./store";

/** Marks the button that opens and closes the popover: a press on it is not "outside". */
export const POPOVER_TOGGLE = "data-mg-popover-toggle";

/** The popover's props. */
type Props = {
  /** The notification shown. */
  id: number;
  /** The status bar's button, where focus goes back. */
  anchor: () => HTMLElement | null;
  /** Called when it closes, for any reason; the status bar then stops drawing it. */
  onClose: () => void;
};

/** The status bar's popover for notification `id`; nothing once that notification is gone. */
export function FailurePopover({ id, anchor, onClose }: Props) {
  const n = useNotifications().find((o) => o.id === id) ?? null;
  const box = useRef<HTMLDivElement>(null);
  const latest = useRef({ anchor, onClose });
  latest.current = { anchor, onClose };

  const close = (restore: boolean) => {
    latest.current.onClose();
    const back = latest.current.anchor();
    if (restore && reachable(back)) back.focus();
  };

  useLayoutEffect(() => {
    box.current?.focus();
  }, []);

  useEffect(() => {
    const press = (e: Event) => {
      const t = e.target instanceof Element ? e.target : null;
      if (t && (box.current?.contains(t) || t.closest(`[${POPOVER_TOGGLE}]`))) return;
      close(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Only with focus inside it, or on nothing: an Escape meant for a field or a menu
      // elsewhere goes there.
      const at = document.activeElement;
      if (!(at === null || at === document.body || box.current?.contains(at))) return;
      e.preventDefault();
      e.stopPropagation();
      close(true);
    };
    const layers = subscribeLayers(() => topLayer() !== null && close(false));
    document.addEventListener("pointerdown", press, true);
    document.addEventListener("keydown", key, true);
    return () => {
      layers();
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("keydown", key, true);
    };
    // Installed once: `close` reads the latest props through a ref.
  }, []);

  // Its notification went (removed in the inbox, cleared): nothing to show.
  useEffect(() => {
    if (n === null) latest.current.onClose();
  }, [n]);

  if (n === null) return null;
  return createPortal(
    <div
      ref={box}
      role="dialog"
      aria-label="Failure"
      tabIndex={-1}
      className="fixed right-3 bottom-7 z-[75] w-80 outline-none"
    >
      <Card
        n={n}
        live={false}
        look="toast"
        beforeAction={() => close(true)}
        onDismiss={() => {
          dismissCard(n.id);
          markRead(n.id);
          close(true);
        }}
      />
    </div>,
    document.body,
  );
}

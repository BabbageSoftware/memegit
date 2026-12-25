/**
 * The inbox: a panel under the bell (`TabBar`) listing every notification of this session,
 * newest first, each with its time, its repository's name when known, and the same card as
 * its toast; `Dismiss` here removes it, and `Clear all` empties the list. It is not a live
 * region.
 *
 * Opening it marks everything read (and what arrives while it is open). It closes with
 * Escape while focus is in it or on nothing (focus goes back to what had it when it opened), with a press outside it, with
 * the bell, and when a dialog opens. After a row's `Dismiss` focus goes to the row now in
 * its place, else to `Clear all`, else to the panel. Opened, it takes the focus itself, so a screen reader
 * says its name and Tab goes on to its buttons.
 *
 * It is a portal, fixed under the top-right corner: opening it moves nothing.
 */
import { useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { createPortal, flushSync } from "react-dom";
import { reachable, subscribeLayers, topLayer } from "../layout/layers";
import { clockTime, oneLine } from "../oplog/text";
import { Card } from "./Card";
import { clearAll, markAllRead, removeNotification, useNotifications } from "./store";

/** Whether the inbox is open. */
let open = false;
/** What had focus when the inbox opened. */
let opener: HTMLElement | null = null;
/** The renders following whether the inbox is open. */
const listeners = new Set<() => void>();

/** Tells every listener that the inbox opened or closed. */
function emit() {
  for (const l of [...listeners]) l();
}

/** Adds a listener for `useSyncExternalStore`; returns the function that removes it. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Whether the inbox is open now. */
export function inboxOpen(): boolean {
  return open;
}

/** Whether the inbox is open, re-rendering when it opens or closes. */
export function useInboxOpen(): boolean {
  return useSyncExternalStore(subscribe, inboxOpen);
}

/** Opens the inbox (the bell, `+N more`, the palette); marks everything read. */
export function openInbox(): void {
  if (open) return;
  const active = typeof document !== "undefined" ? document.activeElement : null;
  opener = active instanceof HTMLElement && active !== document.body ? active : null;
  open = true;
  markAllRead();
  emit();
}

/** Closes the inbox; with `restore`, focus goes back to what had it when it opened. */
export function closeInbox(restore = false): void {
  if (!open) return;
  const back = opener;
  open = false;
  opener = null;
  emit();
  if (restore && reachable(back)) back.focus();
}

/** The bell. */
export function toggleInbox(): void {
  if (open) closeInbox();
  else openInbox();
}

/** Marks the buttons that open or close the inbox themselves: a press on one is not "outside". */
export const INBOX_TOGGLE = "data-mg-inbox-toggle";

/** The inbox panel while it is open, nothing while closed; mounted once by the app. No props. */
export function Inbox() {
  const isOpen = useInboxOpen();
  if (!isOpen) return null;
  return <Panel />;
}

/**
 * The open panel: its heading, `Clear all`, and each notification's card with its time and
 * its repository's name (through `oneLine`). It marks what arrives while open read.
 */
function Panel() {
  const all = useNotifications();
  const panel = useRef<HTMLDivElement>(null);
  const rows = useRef<HTMLUListElement>(null);

  /** Removes row `index`'s notification; focus goes to the row now in its place, else `Clear all`, else the panel. */
  const remove = (id: number, index: number) => {
    flushSync(() => removeNotification(id));
    const next =
      rows.current?.children[index]?.querySelector<HTMLElement>("button") ??
      panel.current?.querySelector<HTMLElement>("[data-mg-clear]") ??
      panel.current;
    next?.focus();
  };

  // What arrives while it is open is seen.
  useEffect(() => {
    if (all.some((n) => n.unread)) markAllRead();
  }, [all]);

  useLayoutEffect(() => {
    panel.current?.focus();
  }, []);

  useEffect(() => {
    const press = (e: Event) => {
      const t = e.target instanceof Element ? e.target : null;
      if (t && (panel.current?.contains(t) || t.closest(`[${INBOX_TOGGLE}]`))) return;
      closeInbox();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Only with focus inside it, or on nothing: an Escape meant for a field or a menu
      // elsewhere goes there.
      const at = document.activeElement;
      if (!(at === null || at === document.body || panel.current?.contains(at))) return;
      e.preventDefault();
      e.stopPropagation();
      closeInbox(true);
    };
    const layers = subscribeLayers(() => topLayer() !== null && closeInbox());
    document.addEventListener("pointerdown", press, true);
    document.addEventListener("keydown", key, true);
    return () => {
      layers();
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("keydown", key, true);
    };
  }, []);

  return createPortal(
    <div
      ref={panel}
      role="dialog"
      aria-label="Notifications"
      tabIndex={-1}
      className="fixed top-10 right-2 z-[75] flex max-h-[70vh] w-96 flex-col overflow-hidden rounded-md border border-border bg-surface text-sm text-fg shadow-lg outline-none"
    >
      <div className="flex shrink-0 items-center gap-2 border-b border-line px-3 py-1.5">
        <h2 className="flex-1 font-semibold">Notifications</h2>
        {all.length > 0 && (
          <button
            type="button"
            data-mg-clear=""
            className="rounded px-1.5 text-xs text-accent hover:underline"
            onClick={() => {
              clearAll();
              panel.current?.focus();
            }}
          >
            Clear all
          </button>
        )}
      </div>
      {all.length === 0 ? (
        <p className="px-3 py-4 text-center text-fg-muted">No notifications.</p>
      ) : (
        <ul ref={rows} className="min-h-0 overflow-y-auto">
          {all.map((n, i) => (
            <li key={n.id}>
              <Card
                n={n}
                live={false}
                look="row"
                header={
                  <div className="mb-0.5 flex gap-2 text-xs text-fg-muted">
                    <span>{clockTime(n.at)}</span>
                    {n.repoName !== null && <span className="min-w-0 truncate">{oneLine(n.repoName)}</span>}
                  </div>
                }
                beforeAction={() => closeInbox(true)}
                onDismiss={() => remove(n.id, i)}
              />
            </li>
          ))}
        </ul>
      )}
    </div>,
    document.body,
  );
}

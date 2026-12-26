/**
 * A context menu at a point: mounted when opened, unmounted when closed. Focus moves to
 * its first enabled item, or to the menu's box when no item is enabled; Up and Down
 * (wrapping), Home and End move between items, and the pointer moving onto an enabled
 * item gives it the focus, so one item is highlighted, never two (a disabled item never
 * has the focus). Enter or Space chooses one; Escape,
 * Tab, a press outside, scrolling or the wheel outside it, losing the window or a modal
 * layer coming up (`layout/layers.ts`) closes it: it never floats over what moved.
 * Focus then returns to what had it before the menu opened, if it is still there.
 *
 * The owner hears which item has the focus (`onItemFocus`, an index into `items`): the
 * item about to be chosen.
 *
 * Items run what they were built with when the menu opened: the menu never rebuilds its
 * subject from a newer list.
 *
 * A button that opens and closes a menu carries `MENU_TOGGLE` and has the focus when it
 * opens it: a press on that button is not a press outside its own menu, so its click closes
 * the menu (as `POPOVER_TOGGLE` does for the popover). For any other menu it is outside.
 *
 * Item labels go through `oneLine`; an item's title (its tooltip) and the menu's own
 * accessible name are shown as the caller gives them.
 *
 * It is kept inside the window above the status bar (`STATUS_BAR_PX`): the bar's running
 * indicator draws above menus, so no item may lie under it.
 */
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { STATUS_BAR_PX } from "../layout/bars";
import { subscribeLayers, topLayer } from "../layout/layers";
import { oneLine } from "../oplog/text";

/** The attribute of a button that toggles a menu: a press on it does not close the menu as outside. */
export const MENU_TOGGLE = "data-mg-menu-toggle";

/** One entry of a menu, or a separator line between entries. */
export type MenuItem =
  | {
      /** The entry's text; shown through `oneLine`, as it may hold a name from the repository. */
      label: string;
      /** Runs when the entry is chosen, right after `onClose` is called and focus has gone back to what had it (when that is still on screen). */
      onSelect: () => void;
      /** Shown, but cannot be focused or chosen. */
      disabled?: boolean;
      /** Why it is disabled, or what it does. */
      title?: string;
      /** Changes or loses something; drawn in the danger colour. */
      danger?: boolean;
      /** One of a choice: whether it is the one chosen (a `menuitemradio`). */
      checked?: boolean;
    }
  | "separator";

/** A menu's props. */
type Props = {
  /** The menu's accessible name. */
  label: string;
  /** Where it opens, in window pixels; moved left or up to stay inside the window, above the status bar. */
  x: number;
  /** See `x`. */
  y: number;
  /** Its entries, as built when it opened. */
  items: MenuItem[];
  /** Called when it closes, for any reason, an entry chosen included; the owner unmounts it. */
  onClose: () => void;
  /** An item received the focus; `index` is its index in `items`. */
  onItemFocus?: (index: number) => void;
};

/** A context menu at (`x`, `y`) listing `items`; see the file's comment for its keys and when it closes. */
export function Menu({ label, x, y, items, onClose, onItemFocus }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ x, y });
  const close = useRef(onClose);
  close.current = onClose;
  // What had focus before the menu opened; it gets it back.
  const before = useRef<HTMLElement | null>(null);

  const buttons = () => [...(box.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]:not(:disabled), [role=menuitemradio]:not(:disabled)") ?? [])];

  // Kept inside the window and above the status bar, measured before it is painted.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setAt({
      x: Math.max(0, Math.min(x, window.innerWidth - width - 4)),
      y: Math.max(0, Math.min(y, window.innerHeight - STATUS_BAR_PX - height - 4)),
    });
  }, [x, y]);

  useEffect(() => {
    const el = box.current;
    before.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // Fixed in the window: taking the focus scrolls nothing, which would close it.
    (buttons()[0] ?? el)?.focus({ preventScroll: true });
    const outside = (e: PointerEvent) => {
      const t = e.target instanceof Element ? e.target : null;
      const toggle = t?.closest(`[${MENU_TOGGLE}]`) ?? null;
      if (box.current?.contains(e.target as Node) || (toggle !== null && toggle === before.current)) return;
      close.current();
    };
    const blur = () => close.current();
    const moved = (e: Event) => {
      if (!box.current?.contains(e.target as Node)) close.current();
    };
    document.addEventListener("pointerdown", outside, true);
    // From the next frame: a scroll its opener made just before (a graph row scrolled into
    // view, then its menu opened) is dispatched after this and must not close it.
    const listenScroll = requestAnimationFrame(() => document.addEventListener("scroll", moved, true));
    document.addEventListener("wheel", moved, { capture: true, passive: true });
    window.addEventListener("blur", blur);
    const stopLayers = subscribeLayers(() => {
      if (topLayer() !== null) close.current();
    });
    return () => {
      stopLayers();
      document.removeEventListener("pointerdown", outside, true);
      cancelAnimationFrame(listenScroll);
      document.removeEventListener("scroll", moved, true);
      document.removeEventListener("wheel", moved, true);
      window.removeEventListener("blur", blur);
      const active = document.activeElement;
      const stranded = !active || active === document.body || (el?.contains(active) ?? false);
      if (stranded && before.current?.isConnected) before.current.focus();
    };
  }, []);

  function onKeyDown(e: KeyboardEvent) {
    const list = buttons();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    let next: number | null = null;
    if (e.key === "ArrowDown") next = (i + 1) % list.length;
    else if (e.key === "ArrowUp") next = (i - 1 + list.length) % list.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = list.length - 1;
    else if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      close.current();
      return;
    } else return;
    e.preventDefault();
    list[next]?.focus();
  }

  return (
    <div
      ref={box}
      role="menu"
      aria-label={label}
      // Takes the focus when no item can, so Escape and Tab still close the menu.
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onContextMenu={(e) => e.preventDefault()}
      // At most the window's height less the status bar and a 4 px margin each side: a longer
      // menu scrolls inside, and never runs under the running indicator.
      style={{ left: at.x, top: at.y, maxHeight: `calc(100vh - ${STATUS_BAR_PX + 8}px)` }}
      className="fixed z-40 flex overflow-y-auto outline-none max-w-md min-w-48 flex-col rounded-md border border-border bg-bg py-1 text-sm text-fg shadow-lg"
    >
      {items.map((item, i) =>
        item === "separator" ? (
          <div key={i} role="separator" className="my-1 border-t border-line" />
        ) : (
          <button
            key={i}
            role={item.checked === undefined ? "menuitem" : "menuitemradio"}
            aria-checked={item.checked}
            type="button"
            disabled={item.disabled}
            title={item.title}
            onFocus={() => onItemFocus?.(i)}
            onPointerEnter={(e) => {
              if (!item.disabled) e.currentTarget.focus();
            }}
            onClick={() => {
              // Focus goes back first, so a dialog the item opens returns it there too.
              if (before.current?.isConnected) before.current.focus();
              close.current();
              item.onSelect();
            }}
            className={`truncate px-3 py-1 text-left focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent focus:bg-surface disabled:text-fg-muted ${
              item.danger ? "text-danger" : ""
            }`}
          >
            {oneLine(item.label)}
          </button>
        ),
      )}
    </div>
  );
}

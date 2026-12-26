/**
 * One modal layer (see `layers.ts`): a scrim over the whole window, put directly in
 * `document.body`, holding the dialog box its children draw. While it is open the rest
 * of the page is inert; while a layer of higher rank (or a later one of the same rank)
 * is above it, it is inert too.
 *
 * A press on the scrim keeps focus where it is and closes nothing. Escape and the Tab trap
 * are handled for the top layer at document level; Escape does what `onEscape` does, and
 * nothing without it. Focus starts on `initialFocus` when the layer opens on top (unless it
 * is inside already). When a layer above closes with focus inside it or nowhere, focus goes
 * back to what had it before that layer opened, else to `initialFocus`. When this layer
 * closes with focus inside it or nowhere, focus returns to what had it before (or to
 * `returnFocus`), when that is still reachable (see `layers.ts`).
 *
 * The dialog box keeps clear of the status bar (`CLEAR_OF_STATUS_BAR`): the bar's running
 * indicator stays live above every layer, so a press meant for the dialog never lands on it.
 *
 * Children get `top` (whether this layer is on top now) and `armed()` (whether it has
 * been on top for `ARMING_MS`), for actions that must not be reached by input meant for
 * something else.
 */
import { useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { CLEAR_OF_STATUS_BAR } from "./bars";
import { armed, openLayer, subscribeLayers, topLayer, type Rank } from "./layers";

/** Each rank's stacking class, so a higher rank draws above a lower one. */
const Z: Record<Rank, string> = { dialog: "z-40", confirm: "z-50", prompt: "z-[60]" };

/** What the children are given: whether the layer is on top now, and whether it is armed. */
export type ModalLayer = { top: boolean; armed: () => boolean };

/** A layer's props. */
type Props = {
  /** The layer's rank in the stack: `dialog`, `confirm` or `prompt`. */
  rank: Rank;
  /** Where focus starts; read when needed, not when rendered. */
  initialFocus: () => HTMLElement | null;
  /** Escape while on top; without it Escape does nothing here. */
  onEscape?: () => void;
  /** Every key aimed at the layer or the page while on top, before Escape and Tab; true when taken. */
  onKey?: (e: KeyboardEvent) => boolean;
  /** Where focus returns on close; given at mount, the default is what had focus at open. */
  returnFocus?: () => HTMLElement | null;
  /** Whether focus may return into a text field on close; default true. */
  mayReturnToEditable?: () => boolean;
  /** The dialog box, drawn with the layer's state. */
  children: (layer: ModalLayer) => ReactNode;
};

/**
 * One layer of the stack, opened when mounted and closed when unmounted, with its scrim in
 * `document.body`. The callbacks are read when called, so the newest props act; the rank and
 * whether `returnFocus` is given are taken at mount.
 */
export function Modal(props: Props) {
  const scrim = useRef<HTMLDivElement>(null);
  const latest = useRef(props);
  latest.current = props;
  const [id, setId] = useState<number | null>(null);
  const top = useSyncExternalStore(subscribeLayers, topLayer);

  useLayoutEffect(() => {
    const layer = openLayer(props.rank, {
      element: () => scrim.current,
      initialFocus: () => latest.current.initialFocus(),
      onEscape: () => latest.current.onEscape?.(),
      onKey: (e) => latest.current.onKey?.(e) ?? false,
      returnFocus: props.returnFocus ? () => latest.current.returnFocus?.() ?? null : undefined,
      mayReturnToEditable: () => latest.current.mayReturnToEditable?.() ?? true,
    });
    setId(layer.id);
    return layer.close;
  }, []);

  const onTop = id !== null && top === id;
  return createPortal(
    <div
      ref={scrim}
      data-mg-layer=""
      className={`fixed inset-0 ${Z[props.rank]} flex items-center justify-center bg-fg/30 p-6 ${CLEAR_OF_STATUS_BAR}`}
      onMouseDown={(e) => e.target === e.currentTarget && e.preventDefault()}
    >
      {props.children({ top: onTop, armed: () => id !== null && armed(id) })}
    </div>,
    document.body,
  );
}

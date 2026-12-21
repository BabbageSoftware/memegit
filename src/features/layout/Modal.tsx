/**
 * One modal layer (see `layers.ts`): a scrim over the whole window, put directly in
 * `document.body`, holding the dialog box its children draw. While it is open the rest
 * of the page is inert; while a layer of higher rank (or a later one of the same rank)
 * is above it, it is inert too.
 *
 * A press on the scrim keeps focus where it is. Escape and the Tab trap are handled for
 * the top layer at document level. Focus starts on `initialFocus` when the layer opens
 * on top, comes back to it when the layer is on top again with focus outside it, and
 * returns to what had it before when the layer closes.
 *
 * Children get `top` (whether this layer is on top now) and `armed()` (whether it has
 * been on top for `ARMING_MS`), for actions that must not be reached by input meant for
 * something else.
 */
import { useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { armed, openLayer, subscribeLayers, topLayer, type Rank } from "./layers";

const Z: Record<Rank, string> = { dialog: "z-40", confirm: "z-50", prompt: "z-[60]" };

export type ModalLayer = { top: boolean; armed: () => boolean };

type Props = {
  rank: Rank;
  initialFocus: () => HTMLElement | null;
  onEscape?: () => void;
  onKey?: (e: KeyboardEvent) => boolean;
  returnFocus?: () => HTMLElement | null;
  mayReturnToEditable?: () => boolean;
  children: (layer: ModalLayer) => ReactNode;
};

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
      className={`fixed inset-0 ${Z[props.rank]} flex items-center justify-center bg-fg/30 p-6 pt-14`}
      onMouseDown={(e) => e.target === e.currentTarget && e.preventDefault()}
    >
      {props.children({ top: onTop, armed: () => id !== null && armed(id) })}
    </div>,
    document.body,
  );
}

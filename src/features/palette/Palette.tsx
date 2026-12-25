/**
 * The command palette's place in the app: nothing while closed, the palette while open
 * (`PaletteDialog.tsx`). The palette's code is its own chunk, out of the launch bundle, loaded
 * in the background after the first frame with the dialogs' (`lazyDialog.tsx`): once it is in,
 * the palette opens at once; a load that fails is told once and closes the palette, and the
 * next open loads again.
 *
 * Opened before its code is in, the palette's layer is held at once, empty (`Waiting`), so its
 * rules already apply: everything behind it is inert, no key but one of an input method's
 * composition reaches a handler behind it, Escape (outside a composition) closes it, and
 * Cmd+K closes it as it does the open palette. Other keys typed while it waits are dropped,
 * not kept for the palette: its input starts empty when the code arrives. Closed
 * while waiting, the code arriving later shows nothing.
 */
import { useRef } from "react";
import { lazyDialog } from "../layout/lazyDialog";
import { Modal } from "../layout/Modal";
import { isComposing, isPaletteShortcut } from "./shortcut";
import { closePalette, usePaletteOpen } from "./store";

/** The palette's props as its place gives them: how it closes. */
type Props = { onClose: () => void };

/**
 * The palette's layer while its code is on the way: an empty box with the palette's name,
 * which holds the focus. It takes every key aimed at it or the page but two kinds: Cmd+K
 * closes it and the rest are dropped; Escape is left to the layer, which closes it
 * (`onEscape`), and a key of an input method's composition is left to the input method.
 */
function Waiting({ onClose }: Props) {
  const box = useRef<HTMLDivElement>(null);
  /** Takes every key aimed at the layer or the page, except Escape (left to `onEscape`) and a composition's keys. */
  function onKey(e: KeyboardEvent): boolean {
    if (isComposing(e) || e.key === "Escape") return false;
    e.preventDefault();
    e.stopPropagation();
    if (isPaletteShortcut(e) && !e.repeat) onClose();
    return true;
  }
  return (
    <Modal rank="dialog" initialFocus={() => box.current} onEscape={onClose} onKey={onKey}>
      {() => <div ref={box} role="dialog" aria-modal="true" aria-label="Command palette" aria-busy="true" tabIndex={-1} className="outline-none" />}
    </Modal>
  );
}

/** The open palette, in its own chunk; `Waiting` until its code arrives; a failed load closes it (`closePalette`). */
const PaletteDialog = lazyDialog<Props>(() => import("./PaletteDialog").then((m) => m.PaletteDialog), {
  fallback: (props) => <Waiting {...props} />,
});

/** The palette while it is open (`usePaletteOpen`), nothing while closed. No props. */
export function Palette() {
  return usePaletteOpen() ? <PaletteDialog onClose={closePalette} /> : null;
}

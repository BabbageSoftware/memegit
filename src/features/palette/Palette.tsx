/**
 * The command palette's place in the app: nothing while closed, the palette while open
 * (`PaletteDialog.tsx`). The palette's code is its own chunk, out of the launch bundle, loaded
 * in the background after the first frame with the dialogs' (`lazyDialog.tsx`, UI-8): once it
 * is in, the palette opens at once; opened before, it shows once the code arrives; a load that
 * fails is told once and closes the palette, and the next open loads again.
 */
import { lazyDialog } from "../layout/lazyDialog";
import { closePalette, usePaletteOpen } from "./store";

/** The open palette, in its own chunk; a failed load closes it (`closePalette`). */
const PaletteDialog = lazyDialog<{ onClose: () => void }>(() => import("./PaletteDialog").then((m) => m.PaletteDialog));

/** The palette while it is open (`usePaletteOpen`), nothing while closed. No props. */
export function Palette() {
  return usePaletteOpen() ? <PaletteDialog onClose={closePalette} /> : null;
}

/**
 * Dialogs opened rarely, each in its own chunk, out of the launch bundle. Parts that are not
 * dialogs but open the same way load through it too: the conflict editor
 * (`changes/ChangesPanel.tsx`) and the command palette (`palette/Palette.tsx`).
 *
 * `prefetchDialogs()` loads every one once in the background after the first frame and the
 * first graph rows, or `PREFETCH_WAIT_MS` after the first frame if no rows come first
 * (`Root.tsx`),
 * so no first open waits on its code: once a dialog's code is in, it renders at once, as if
 * it had never been split, and never suspends (as `terminal/xtermChunk.ts` renders xterm).
 * Opened before its code is in, it shows once the code arrives; meanwhile its `fallback` is
 * shown, if it gives one (the palette holds its layer so), else nothing.
 *
 * A load that fails is not kept: the next open tries again. A failed open is told once, with
 * the dialog's own sentence if it gives one (`failed`), else `DIALOG_NOT_LOADED`, and the
 * dialog closes (its `onClose`); a failed load in the background is not told, since the
 * person asked for nothing.
 */
import { lazy, Suspense, useEffect, useState, type ComponentType, type LazyExoticComponent, type ReactNode } from "react";
import { notifyError } from "../oplog/Notice";

/** The sentence told when a dialog's code does not load. */
export const DIALOG_NOT_LOADED = "The dialog could not be loaded.";

/** Every dialog's background load, in the order the dialogs were declared. */
const preloads: (() => Promise<unknown>)[] = [];

/** What a dialog may give besides its loader. */
export type LazyOptions<P> = {
  /** Shown, with the dialog's props, while an open waits for the code; nothing without it. */
  fallback?: (props: P) => ReactNode;
  /** The sentence told when an open's code does not load; `DIALOG_NOT_LOADED` without it. */
  failed?: string;
};

/**
 * A dialog loaded by `load` (which resolves with its component). Render it as the component
 * itself; its `Suspense` boundary is its own.
 */
export function lazyDialog<P extends { onClose: () => void }>(load: () => Promise<ComponentType<P>>, options: LazyOptions<P> = {}): ComponentType<P> {
  let loaded: ComponentType<P> | null = null;
  let loading: Promise<ComponentType<P>> | null = null;
  const fetch = () =>
    (loading ??= load().then(
      (c) => (loaded = c),
      (e) => {
        loading = null; // the next open, or the next prefetch, tries again
        throw e;
      },
    ));

  /** Closes the dialog that could not load. */
  function Failed({ onClose }: P) {
    useEffect(() => {
      onClose();
    }, [onClose]);
    return null;
  }

  const waitFor = (): LazyExoticComponent<ComponentType<P>> =>
    lazy(() =>
      fetch().then(
        (c) => ({ default: c }),
        (e) => {
          // Told here, once per failed open, whether or not the dialog is still open; the
          // next open makes a new lazy one, which loads again.
          waiting = waitFor();
          notifyError({ kind: "Internal", message: options.failed ?? DIALOG_NOT_LOADED, detail: String(e) });
          return { default: Failed };
        },
      ),
    );
  let waiting = waitFor();

  preloads.push(() => fetch().then(undefined, () => {}));

  function Dialog(props: P) {
    // Chosen once per open: a load that ends while the dialog waits does not remount it.
    const [shown] = useState<{ C: ComponentType<P>; waits: boolean }>(() =>
      loaded ? { C: loaded, waits: false } : { C: waiting as unknown as ComponentType<P>, waits: true },
    );
    const C = shown.C;
    if (!shown.waits) return <C {...props} />;
    return (
      <Suspense fallback={options.fallback ? options.fallback(props) : null}>
        <C {...props} />
      </Suspense>
    );
  }
  return Dialog;
}

/**
 * Loads every dialog's code once, one chunk per idle moment (`requestIdleCallback`, or a
 * zero timeout in WebKit, which lacks it), so no load holds a frame.
 */
export function prefetchDialogs(): void {
  const queue = [...preloads];
  const idle: (cb: () => void) => void =
    typeof window.requestIdleCallback === "function" ? (cb) => window.requestIdleCallback(cb) : (cb) => setTimeout(cb, 0);
  const next = () => {
    const load = queue.shift();
    if (!load) return;
    void load().then(() => idle(next));
  };
  idle(next);
}

/** Loads every dialog's code at once; resolves when all are in (a failed one left out). */
export function loadDialogs(): Promise<void> {
  return Promise.all(preloads.map((load) => load())).then(() => undefined);
}

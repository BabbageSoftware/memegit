/**
 * The one confirmation every destructive action asks for (§7.6): discard, hard reset,
 * force delete of an unmerged branch, stash drop, force push.
 *
 * `confirm` resolves `true` only when the person chooses the action. Confirmations are
 * shown one at a time, in the order asked: one asked while another is open waits, and
 * the open one says how many are waiting, so none is lost or hidden behind another.
 * Nothing is shown unless a `<ConfirmDialog />` is mounted (the app mounts one).
 */

export type ConfirmOptions = {
  /** What is about to happen, short: "Discard changes to a.txt?" */
  title: string;
  /** What is lost, in full. Plain text; line breaks are kept. */
  body: string;
  /** The action button's label: "Discard". */
  action: string;
  /** Every confirmation is for something that cannot be undone. */
  danger: true;
};

export type ConfirmRequest = {
  options: ConfirmOptions;
  /** The control that had focus when it was asked; focus goes back to it. */
  returnFocus: HTMLElement | null;
  answer: (yes: boolean) => void;
};

/** What the dialog shows: the open request and how many wait behind it. */
export type ConfirmQueue = { open: ConfirmRequest | null; waiting: number };

// WebKit on macOS does not focus a button when it is clicked, so the control that asked
// is also known by the last press: the nearest focusable element under the pointer.
let pressed: HTMLElement | null = null;
if (typeof document !== "undefined") {
  document.addEventListener(
    "pointerdown",
    (e) => {
      const target = e.target instanceof Element ? e.target.closest<HTMLElement>("button, a[href], input, select, textarea, [tabindex]") : null;
      pressed = target;
    },
    true,
  );
}

/** The control that asked: the focused one, else the one last pressed. */
function invoker(): HTMLElement | null {
  const focused = document.activeElement;
  if (focused instanceof HTMLElement && focused !== document.body) return focused;
  return pressed?.isConnected ? pressed : null;
}

let queue: ConfirmRequest[] = [];
let snapshot: ConfirmQueue = { open: null, waiting: 0 };
const listeners = new Set<() => void>();

function changed() {
  snapshot = { open: queue[0] ?? null, waiting: Math.max(0, queue.length - 1) };
  for (const l of [...listeners]) l();
}

export function confirm(options: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    const request: ConfirmRequest = {
      options,
      returnFocus: invoker(),
      answer: (yes) => {
        if (queue[0] !== request) return; // answered already
        queue = queue.slice(1);
        changed();
        resolve(yes);
      },
    };
    queue = [...queue, request];
    changed();
  });
}

/** For `useSyncExternalStore`. */
export function subscribeConfirm(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function confirmQueue(): ConfirmQueue {
  return snapshot;
}

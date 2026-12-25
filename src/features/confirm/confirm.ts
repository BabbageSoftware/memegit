/**
 * The one confirmation every destructive action asks for (§7.6): discard, hard reset,
 * force delete of an unmerged branch, stash drop, force push.
 *
 * `confirm` resolves `true` only when the person chooses the action. Confirmations are
 * shown one at a time, in the order asked: one asked while another is open waits, and
 * the open one says how many are waiting, so none is lost or hidden behind another.
 * Nothing is shown unless a `<ConfirmDialog />` is mounted (the app mounts one).
 *
 * A confirmation that has lost its subject (its panel closed, its repository went away,
 * its file changed) is withdrawn by aborting `signal`: it leaves the queue, or closes if
 * it is open, and settles `false`. Once withdrawn it can no longer be answered, not even
 * by a press already on its way.
 *
 * The same confirmation (same title, body and action) asked again while it waits or is
 * open, as a quick second click on Discard asks it, is not queued twice: the second
 * settles `false` at once, and the first stands.
 */

/**
 * Whether the write a confirmation asks about can be undone with Cmd+Z, as the core
 * answered just before it was shown (`askCover`); `reason` says why not, when known.
 */
export type UndoNote = { kind: "undoable" } | { kind: "final"; reason: string | null };

export type ConfirmOptions = {
  /** What is about to happen, short: "Discard changes to a.txt?" */
  title: string;
  /** What is lost, in full. Plain text; line breaks are kept. */
  body: string;
  /** The action button's label: "Discard". */
  action: string;
  /** Every confirmation is for something destructive, undoable or not. */
  danger: true;
  /** Whether it can be undone; absent: it cannot (`{ kind: "final", reason: null }`). */
  undo?: UndoNote;
  /** Aborting it withdraws the confirmation, which then settles `false`. */
  signal?: AbortSignal;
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
  const { signal } = options;
  if (signal?.aborted) return Promise.resolve(false);
  const same = (o: ConfirmOptions) => o.title === options.title && o.body === options.body && o.action === options.action;
  if (queue.some((r) => same(r.options))) return Promise.resolve(false);
  return new Promise((resolve) => {
    const withdraw = () => {
      if (!queue.includes(request)) return;
      queue = queue.filter((r) => r !== request);
      changed();
      resolve(false);
    };
    const request: ConfirmRequest = {
      options,
      returnFocus: invoker(),
      answer: (yes) => {
        if (queue[0] !== request) return; // answered or withdrawn already
        signal?.removeEventListener("abort", withdraw);
        queue = queue.slice(1);
        changed();
        resolve(yes);
      },
    };
    signal?.addEventListener("abort", withdraw, { once: true });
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

/** Tests only: answers every waiting confirmation no, so none outlives its test. */
export function resetConfirmsForTests(): void {
  while (queue.length > 0) queue[0].answer(false);
}

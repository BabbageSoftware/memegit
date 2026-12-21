/**
 * The app's one way to show a failure: `notifyError` adds a notice, `<Notices />`
 * (mounted once by the app) shows them until dismissed.
 *
 * Git's output can contain anything, so `message` and `detail` are shown as text only,
 * never as HTML, with their line breaks kept; long output scrolls inside its notice.
 * The same failure reported again while it is still shown is not added twice, and only
 * the latest {@link MAX_NOTICES} are kept.
 */
import { useSyncExternalStore } from "react";
import type { CoreError } from "../../ipc/bindings";

/** How many notices are kept at once; the oldest go first. */
export const MAX_NOTICES = 5;

type Notice = { id: number; error: CoreError };

let notices: Notice[] = [];
let nextId = 1;
const listeners = new Set<() => void>();

function set(next: Notice[]) {
  notices = next;
  for (const l of [...listeners]) l();
}

/** Shows `err`'s message and, when present, its detail. */
export function notifyError(err: CoreError): void {
  const detail = err.detail ?? null;
  if (notices.some((n) => n.error.message === err.message && (n.error.detail ?? null) === detail)) return;
  set([...notices, { id: nextId++, error: { kind: err.kind, message: err.message, detail } }].slice(-MAX_NOTICES));
}

/** Removes every notice. */
export function clearNotices(): void {
  set([]);
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function Notices() {
  const shown = useSyncExternalStore(subscribe, () => notices);
  if (shown.length === 0) return null;
  return (
    <ul aria-label="Errors" className="flex shrink-0 flex-col gap-px border-b border-border text-sm">
      {shown.map(({ id, error }) => (
        <li key={id} role="alert" className="flex items-start gap-2 bg-surface px-3 py-1">
          <div className="min-w-0 flex-1">
            <p className="break-words whitespace-pre-wrap text-accent">{error.message}</p>
            {error.detail && (
              <pre className="mt-1 max-h-40 overflow-auto font-mono text-xs break-words whitespace-pre-wrap text-fg-muted">
                {error.detail}
              </pre>
            )}
          </div>
          <button
            aria-label="Dismiss"
            className="shrink-0 rounded px-1.5 hover:bg-bg"
            onClick={() => set(notices.filter((n) => n.id !== id))}
          >
            ×
          </button>
        </li>
      ))}
    </ul>
  );
}

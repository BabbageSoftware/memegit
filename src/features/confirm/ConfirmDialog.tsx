/**
 * Shows the open confirmation from `confirm` as a modal dialog. Focus starts on Cancel;
 * Escape cancels; Tab and Shift+Tab stay inside the dialog; Enter acts only on the
 * button that has focus, so it confirms only when the action itself is focused. When
 * answered, focus goes back to the control that asked, if it is still on screen.
 */
import { useEffect, useId, useRef, useSyncExternalStore, type KeyboardEvent } from "react";
import { confirmQueue, subscribeConfirm, type ConfirmRequest } from "./confirm";

export function ConfirmDialog() {
  const { open, waiting } = useSyncExternalStore(subscribeConfirm, confirmQueue);
  if (!open) return null;
  // A new request gets a new dialog, so focus starts on Cancel again.
  return <Dialog key={requestKey(open)} request={open} waiting={waiting} />;
}

const keys = new WeakMap<ConfirmRequest, number>();
let nextKey = 0;
function requestKey(r: ConfirmRequest): number {
  let key = keys.get(r);
  if (key === undefined) keys.set(r, (key = nextKey++));
  return key;
}

function Dialog({ request, waiting }: { request: ConfirmRequest; waiting: number }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const act = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const bodyId = useId();
  const { options } = request;

  useEffect(() => {
    cancel.current?.focus();
  }, []);

  function answer(yes: boolean) {
    const back = request.returnFocus;
    request.answer(yes);
    // After the dialog has gone; a later confirmation takes focus itself.
    queueMicrotask(() => {
      if (back?.isConnected && !document.querySelector("[data-confirm-dialog]")) back.focus();
    });
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      answer(false);
    } else if (e.key === "Tab") {
      e.preventDefault();
      const next = document.activeElement === cancel.current ? act.current : cancel.current;
      next?.focus();
    }
  }

  return (
    // A press outside the dialog leaves focus inside it, so Escape still cancels.
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-fg/30 p-6" onMouseDown={(e) => e.target === e.currentTarget && e.preventDefault()}>
      <div
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={bodyId}
        data-confirm-dialog=""
        onKeyDown={onKeyDown}
        className="flex max-h-full w-full max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="font-semibold break-words">
          {options.title}
        </h2>
        <p id={bodyId} className="min-h-0 overflow-y-auto break-words whitespace-pre-wrap">
          {options.body}
        </p>
        {waiting > 0 && (
          <p className="text-xs text-fg-muted">
            {waiting} more waiting for an answer after this one.
          </p>
        )}
        <div className="flex justify-end gap-2">
          <button
            ref={cancel}
            type="button"
            className="rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => answer(false)}
          >
            Cancel
          </button>
          <button
            ref={act}
            type="button"
            className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => answer(true)}
          >
            {options.action}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * Shows the open confirmation from `confirm` as a modal dialog. Focus starts on Cancel;
 * Escape cancels; Tab and Shift+Tab stay inside the dialog; Enter acts only on the
 * button that has focus, so it confirms only when the action itself is focused. When
 * answered or withdrawn, focus goes back to the control that asked, if it is still on
 * screen; otherwise it is left where it falls (the page), never on another control.
 *
 * The action is drawn as destructive (filled in the theme's danger colour), and the
 * dialog and its action button are described as "cannot be undone" for screen readers.
 *
 * A credential prompt (`PromptLayer`) is drawn above it. While one is shown this dialog
 * is inert: it does not take focus and ignores every key and press, so nothing meant
 * for the prompt can answer it. When the prompt closes, focus comes back to Cancel.
 */
import { useEffect, useId, useRef, useSyncExternalStore, type KeyboardEvent } from "react";
import { promptShown, subscribePrompts } from "../remotes/PromptDialog";
import { confirmQueue, subscribeConfirm, type ConfirmRequest } from "./confirm";

export function ConfirmDialog() {
  const { open, waiting } = useSyncExternalStore(subscribeConfirm, confirmQueue);
  const covered = useSyncExternalStore(subscribePrompts, promptShown);
  if (!open) return null;
  // A new request gets a new dialog, so focus starts on Cancel again.
  return <Dialog key={requestKey(open)} request={open} waiting={waiting} covered={covered} />;
}

const keys = new WeakMap<ConfirmRequest, number>();
let nextKey = 0;
function requestKey(r: ConfirmRequest): number {
  let key = keys.get(r);
  if (key === undefined) keys.set(r, (key = nextKey++));
  return key;
}

function Dialog({ request, waiting, covered }: { request: ConfirmRequest; waiting: number; covered: boolean }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const act = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const bodyId = useId();
  const dangerId = useId();
  const { options } = request;

  // Focus starts on Cancel, and comes back to it when a prompt above closes.
  useEffect(() => {
    if (!covered) cancel.current?.focus();
  }, [covered]);

  useEffect(() => {
    const dialog = box.current;
    // Answered or withdrawn: focus goes back to the control that asked, unless it moved
    // elsewhere meanwhile. A next confirmation then takes focus in its own mount effect.
    return () => {
      const active = document.activeElement;
      const stranded = !active || active === document.body || (dialog?.contains(active) ?? false);
      if (stranded && request.returnFocus?.isConnected) request.returnFocus.focus();
    };
  }, [request]);

  const answer = (yes: boolean) => {
    if (!covered) request.answer(yes);
  };

  function onKeyDown(e: KeyboardEvent) {
    if (covered) {
      e.preventDefault();
      return;
    }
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
    <div
      inert={covered}
      aria-hidden={covered || undefined}
      className="fixed inset-0 z-50 flex items-center justify-center bg-fg/30 p-6"
      onMouseDown={(e) => e.target === e.currentTarget && e.preventDefault()}
    >
      <div
        ref={box}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={`${dangerId} ${bodyId}`}
        data-confirm-dialog=""
        onKeyDown={onKeyDown}
        className="flex max-h-full w-full max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <p id={dangerId} className="flex items-center gap-1.5 text-xs font-semibold text-danger">
          <span aria-hidden="true">⚠</span>
          This cannot be undone.
        </p>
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
            aria-describedby={dangerId}
            className="rounded border border-danger bg-danger px-3 py-1 font-semibold text-bg hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-danger"
            onClick={() => answer(true)}
          >
            {options.action}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * Shows the open confirmation from `confirm` as a modal dialog on the layer stack
 * (`layout/Modal`). Focus starts on Cancel; Escape cancels; Tab and Shift+Tab stay inside
 * the dialog; Enter acts only on the button that has focus, so it confirms only when the
 * action itself is focused. When answered or withdrawn, focus goes back to the control
 * that asked, if it is still on screen; otherwise it is left where it falls (the page),
 * never on another control.
 *
 * The title is one line of text (a line break or hidden character in a name from the
 * repository is shown as a code point) and scrolls within bounds; the body shows hidden
 * characters the same way and keeps its own line breaks.
 *
 * The action is drawn as destructive (filled in the theme's danger colour). The line above
 * the title says whether the action can be undone ("You can undo this with ⌘Z.", Ctrl+Z
 * off macOS, or "⚠ This cannot be undone." with the reason when known); the dialog and its action
 * button are described by that line for screen readers.
 * The action does nothing until the dialog has been on top for `ARMING_MS`, by pointer
 * or keyboard, so a double click or a key meant for something else never confirms it.
 * While another write of the confirmation's repository runs (`repoId`), the action is
 * aria-disabled with `Wait for “…” to finish` as its tip and a line saying so, and does
 * nothing; it is usable again when that write ends.
 *
 * A credential prompt is drawn above it. While one is shown this dialog is inert and
 * ignores every key and press, so nothing meant for the prompt can answer it. When the
 * prompt closes, focus comes back to Cancel.
 */
import { useId, useRef, useSyncExternalStore } from "react";
import { keyLabel } from "../../platform";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine, visibleText } from "../oplog/text";
import { confirmQueue, subscribeConfirm, type ConfirmRequest } from "./confirm";

/** The open confirmation as a dialog, or nothing when none is open; mounted once by the app. No props. */
export function ConfirmDialog() {
  const { open, waiting } = useSyncExternalStore(subscribeConfirm, confirmQueue);
  if (!open) return null;
  // A new request gets a new dialog, so focus starts on Cancel again.
  return <Dialog key={requestKey(open)} request={open} waiting={waiting} />;
}

/** A number per request, so each new request mounts a new dialog. */
const keys = new WeakMap<ConfirmRequest, number>();
/** The number the next request gets. */
let nextKey = 0;
/** Request `r`'s number, given the first time it is asked for. */
function requestKey(r: ConfirmRequest): number {
  let key = keys.get(r);
  if (key === undefined) keys.set(r, (key = nextKey++));
  return key;
}

/**
 * One confirmation: `request` is the open one, `waiting` how many wait behind it. The
 * title goes through `oneLine` and the body through `visibleText`; the action's label is
 * shown as the caller wrote it. Cancel answers while the dialog is on top; the action only
 * once it is armed.
 */
function Dialog({ request, waiting }: { request: ConfirmRequest; waiting: number }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const bodyId = useId();
  const dangerId = useId();
  const { options } = request;
  const undo = options.undo ?? { kind: "final", reason: null };
  // No repository: no gate to wait for (a repository id is never negative).
  const running = useWriteInFlight(options.repoId ?? -1);
  const busy = options.repoId === undefined ? null : busyText(running);

  return (
    <Modal
      rank="confirm"
      initialFocus={() => cancel.current}
      onEscape={() => request.answer(false)}
      returnFocus={() => request.returnFocus}
    >
      {({ top, armed }) => (
        <div
          role="alertdialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-describedby={`${dangerId} ${bodyId}`}
          data-confirm-dialog=""
          className="flex max-h-full w-full max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          {undo.kind === "undoable" ? (
            <p id={dangerId} className="text-xs text-fg-muted">
              You can undo this with {keyLabel("Z")}.
            </p>
          ) : (
            <p id={dangerId} className="flex items-center gap-1.5 text-xs font-semibold text-danger">
              <span aria-hidden="true">⚠</span>
              {undo.reason === null ? "This cannot be undone." : `This cannot be undone: ${undo.reason}.`}
            </p>
          )}
          <h2 id={titleId} className="max-h-24 min-h-0 shrink-0 overflow-y-auto font-semibold break-words">
            {oneLine(options.title)}
          </h2>
          <p id={bodyId} className="min-h-0 select-text overflow-y-auto break-words whitespace-pre-wrap">
            {visibleText(options.body)}
          </p>
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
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
              onClick={() => top && request.answer(false)}
            >
              Cancel
            </button>
            <button
              type="button"
              aria-describedby={dangerId}
              aria-disabled={busy ? true : undefined}
              title={busy ?? undefined}
              className="rounded border border-danger bg-danger px-3 py-1 font-semibold text-bg hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-danger aria-disabled:opacity-50"
              onClick={() => armed() && busy === null && request.answer(true)}
            >
              {options.action}
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}

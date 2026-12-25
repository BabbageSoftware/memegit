/**
 * One notification as a card: the toast, the status bar's popover and the inbox's row all
 * draw this. It shows the mark of its kind (a cross for an error, a dot for information),
 * the message, how many times it was raised while unread, Git's output in three lines with
 * `Show more` / `Show less`, `Show in operation log` when a command ran, the notification's
 * own action (and its second offer, when it has one), and `Dismiss` (described by the message). Whether the output is cut is measured after layout
 * (`measure.ts`), again when the text or the card's width changes, so wrapped lines count
 * as the toast, the popover and the inbox (each its own width) draw them.
 *
 * Only the toast is live (`live`): an error's card is an alert, information's a status. The
 * popover and the inbox show the same card without announcing it again.
 *
 * Git's output can contain anything: message and detail are shown as text only, through
 * `visibleText`, never as HTML.
 */
import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { CloseIcon, ErrorMarkIcon, InfoMarkIcon } from "../icons/icons";
import { entryMissing, showLogEntry, useBottomPanel } from "../layout/panelState";
import { visibleText } from "../oplog/text";
import { overflows } from "./measure";
import { addNotification, runAction, type Notification } from "./store";

/** How the card is framed: `toast` a floating box (the toast and the popover), `row` a row of the inbox's list. */
export type CardLook = "toast" | "row";

/** A card's props. */
type Props = {
  /** The notification shown. */
  n: Notification;
  /** Announced: an error as an alert, information as a status. Only the toast is. */
  live: boolean;
  /** The frame drawn. */
  look: CardLook;
  /** Its `Dismiss` was pressed: what that does is the place's own (the toast hides the card, the inbox deletes it). */
  onDismiss: () => void;
  /** Runs before the action does (the inbox closes first). */
  beforeAction?: () => void;
  /** A line above the message (the inbox's time and repository). */
  header?: ReactNode;
};

/**
 * Opens the operation log on entry `seq` if the log still keeps it. If not, the link says
 * so and the bottom panel is left as it is.
 */
function followLink(seq: number) {
  commands.oplogList().then(
    (kept) => (kept.some((e) => e.seq === seq) ? showLogEntry(seq) : entryMissing(seq)),
    (e) => {
      const err = toCoreError(e);
      addNotification({ kind: "error", message: err.message, detail: err.detail ?? null });
    },
  );
}

/**
 * One notification's card. The message and the detail go through `visibleText`; the
 * offers' button labels are the callers' own and are shown as given (one holds a branch
 * name: a stopped finish's `Finish feature NAME…`). The offer buttons run the
 * notification's offers through `runAction`; the log link asks the core for the kept
 * entries (`oplog_list`) and reports a failure of that as a new notification.
 */
export function Card({ n, live, look, onDismiss, beforeAction, header }: Props) {
  const { missing } = useBottomPanel();
  const [more, setMore] = useState(false);
  const [cut, setCut] = useState(false);
  const pre = useRef<HTMLPreElement>(null);
  const error = n.kind === "error";
  const messageId = useId();

  // Collapsed, the output is clamped to three lines: whether that cuts it is measured.
  useLayoutEffect(() => {
    const el = pre.current;
    if (el === null || more) return;
    const measure = () => setCut(overflows(el));
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    return () => watch.disconnect();
  }, [n.detail, more]);
  const frame =
    look === "toast" ? "rounded-md border border-border bg-surface px-3 py-2 shadow" : "border-b border-line bg-surface px-3 py-2";
  return (
    <div role={live ? (error ? "alert" : "status") : undefined} className={`flex items-start gap-2 text-sm text-fg ${frame}`}>
      <span data-mark={n.kind} aria-hidden="true" className={`mt-0.5 shrink-0 ${error ? "text-danger" : "text-accent"}`}>
        {error ? <ErrorMarkIcon className="size-4" /> : <InfoMarkIcon className="size-4" />}
      </span>
      <div className="min-w-0 flex-1">
        {header}
        <div className="flex items-start gap-2">
          <p id={messageId} className={`max-h-24 min-w-0 flex-1 select-text overflow-y-auto break-words whitespace-pre-wrap ${error ? "text-danger" : "text-fg"}`}>
            {visibleText(n.message)}
          </p>
          {n.count > 1 && <span className="shrink-0 text-xs text-fg-muted">×{n.count}</span>}
        </div>
        {n.detail !== null && n.detail !== "" && (
          <>
            <pre
              ref={pre}
              className={`mt-1 select-text font-mono text-xs break-words whitespace-pre-wrap text-fg-muted ${more ? "max-h-40 overflow-auto" : "line-clamp-3 overflow-hidden"}`}
            >
              {visibleText(n.detail)}
            </pre>
            {(cut || more) && (
              <button type="button" className="text-xs text-accent hover:underline" onClick={() => setMore((m) => !m)}>
                {more ? "Show less" : "Show more"}
              </button>
            )}
          </>
        )}
        {(n.logEntry !== null || n.action !== null || n.also !== null) && (
          <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1">
            {n.logEntry !== null &&
              (missing.has(n.logEntry) ? (
                <p className="text-xs text-fg-muted">This command is no longer in the operation log.</p>
              ) : (
                <button type="button" className="text-xs text-accent hover:underline" onClick={() => followLink(n.logEntry!)}>
                  Show in operation log
                </button>
              ))}
            {n.action && (
              <button
                type="button"
                className="rounded border border-border px-2 py-0.5 text-xs hover:bg-bg"
                onClick={() => {
                  beforeAction?.();
                  runAction(n.id);
                }}
              >
                {n.action.label}
              </button>
            )}
            {n.also && (
              <button
                type="button"
                className="rounded border border-border px-2 py-0.5 text-xs hover:bg-bg"
                onClick={() => {
                  beforeAction?.();
                  runAction(n.id, "also");
                }}
              >
                {n.also.label}
              </button>
            )}
          </div>
        )}
      </div>
      <button
        type="button"
        aria-label="Dismiss"
        // Several cards each have one: the message says which notification it dismisses.
        aria-describedby={messageId}
        title="Dismiss"
        className="shrink-0 rounded p-0.5 text-fg-muted hover:bg-bg hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
        onClick={onDismiss}
      >
        <CloseIcon className="size-3.5" />
      </button>
    </div>
  );
}
